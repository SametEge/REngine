# REngine architecture

**Phase 2 • Protocol v1 draft**

This document defines how a single authoring project becomes an editable 3D world, a local playtest and a synchronized room. The protocol can still change before its first network release.

## What runs today

| Boundary | Implemented and testable | Planned integration |
| --- | --- | --- |
| Project | Stable IDs, primitives, imported mesh references, transforms, colors, sun, deletion, atomic replay, undo/redo and a snapshot viewer | Persistent asset manifest, shared files and room history |
| World | Disposable Bevy ECS playtests at 60 Hz, keyboard movement, pickup rules, box obstacles, sound, animated campfire, typed generational asset pools | Rigid bodies and general rules |
| Desktop | Native event loop, textured meshes, hierarchy with groups, inspector, camera, move, rotate and scale handles, file drops and proposal previews | Collaborative selection and presence overlays |
| AI | Local credential store, HTTP provider adapters and Codex, validated proposals, Meshy OAuth and Blender jobs | Shared work regions and room conflict checks |
| Rooms | Outgoing edit queue, replaceable presence slot and packet types | Transport worker, server authority, join, lease and recovery protocols |

The following sections describe the current editor and the target room design. The [desktop runtime](../crates/rengine_runtime/src/application.rs) opens a local project. External requests require user action. Only Meshy sign-in opens a temporary loopback listener. The server binary has no room listener yet.

## 1. Dependency direction

Each arrow represents a direct workspace dependency. External crates stay at the boundary that owns their resources. The two executables are independent roots.

```mermaid
flowchart TD
    rengine_editor --> rengine_runtime
    rengine_server --> rengine_collab
    rengine_runtime --> rengine_core
    rengine_runtime --> rengine_assets
    rengine_runtime --> rengine_ecs
    rengine_runtime --> rengine_render
    rengine_runtime --> rengine_ui
    rengine_runtime --> rengine_audio
    rengine_runtime --> rengine_physics
    rengine_runtime --> rengine_ai
    rengine_runtime --> rengine_collab
    rengine_render --> rengine_assets
    rengine_render --> rengine_core
    rengine_audio --> rengine_assets
    rengine_ui --> rengine_core
    rengine_ui --> rengine_ai
    rengine_ui --> rengine_assets
    rengine_physics --> rengine_core
    rengine_ai --> rengine_core
    rengine_collab --> rengine_core
```

| Crate | Responsibility | Primary external boundary |
| --- | --- | --- |
| `rengine_core` | Own portable data, identity, validation and ordered replay. | Serde, UUID, thiserror |
| `rengine_assets` | Allocate typed handles, validate static GLB meshes and biped skins and run the trusted Blender bridge. | slotmap, image, Blender |
| `rengine_ecs` | Own the local world, scheduler and fixed clock. | standalone bevy_ecs |
| `rengine_render` | Batch mesh instances, manage GPU buffers, depth, shadows and off-screen color. | wgpu |
| `rengine_ui` | Present the viewport, panels, overlays and intents for the controller. | egui, egui-wgpu, egui-winit |
| `rengine_audio` | Own decoded clips, playback handles and the audio device. | kira |
| `rengine_physics` | Bind authored entities to disposable bodies and colliders. | rapier3d |
| `rengine_ai` | Keep provider state local and convert validated tool proposals into edits. | Tokio, reqwest, keyring |
| `rengine_collab` | Separate reliable project messages from replaceable presence. Own room protocol adapters. | Tokio, crossbeam-queue |
| `rengine_runtime` | Connect project, simulation, UI and background workers. Own native lifecycle transitions. | winit |
| `rengine_editor` | Start the desktop application and report startup failures. | runtime |
| `rengine_server` | Host room workers without a window, GPU, credential store or AI client. | collaboration |

[Cargo.toml](../Cargo.toml) centralizes versions, Rust 2024, resolver 3 and lints. [Cargo.lock](../Cargo.lock) pins one build graph. Keep `wgpu` and the three egui packages compatible as a unit. The renderer and UI must share a device and the same Rust types. Run `cargo tree -i wgpu` after an upgrade. The desktop integration test must compile a call across that boundary.

## 2. Project identity and atomic editing

A room owns one committed `ProjectSnapshot`. A solo project uses the same reducer locally. Each editor maintains its own UI state, camera, speculative drag preview and ECS projection. Only committed changes enter the project.

### Representation

- `EntityUid` is a canonical lowercase, hyphenated RFC-variant UUID v4. The authoring client allocates it once, before submission. It survives save, reload, reconnect and undo. A room tracks retired IDs so an unrelated spawn cannot revive a deleted object. Only a validated history restore may do so.
- Runtime maps resolve `EntityUid` to a local Bevy `Entity` and optional Rapier handle. Runtime keys have no wire representation. Cross-references in files use stable IDs.
- A transform holds absolute world translation in meters, XYZW unit rotation and positive local scale. Axes are right-handed, +Y up and -Z forward. Values are finite `f32`. Positions are bounded to ±100,000 m, scale to [0.001, 1000], quaternion components to [-1, 1] and squared norm error to 0.00001. Validate before conversion and reject invalid values after conversion. Scene colors use sRGB, while the lighting pass and AI tool inputs use linear RGB.
- The current snapshot serializes `revision`, `lighting` and an ordered `entities` map keyed by `EntityUid`. Imported meshes reference local assets by stable ID. The full snapshot envelope will add protocol and schema versions, project ID, materials, physics descriptors, trigger rules, a virtual file tree, an asset manifest and retired IDs. Each shared asset will carry a content digest, media type and byte length. Transfer raw blobs in bounded chunks separately from edits. Verify length and digest before activation.
- Persist and transmit only allowlisted project data. Exclude provider configuration, keys, prompts, account details, local paths, tokens, peer presence, selections, leases, undo UI state and simulation objects.

### Scene operations

The [batch fixture](examples/op-batch.json) creates a gate placeholder and then moves it. A batch has a non-nil UUID `batch_id`, an unsigned 64-bit `base_revision` and an ordered array `ops` of 1–64 operations. The enclosing authenticated room session supplies project and actor identity. The `op` discriminator uses snake case. Reject unknown fields and unknown operation kinds. Require unique object keys at the wire decoder before converting to a JSON tree.

The limit of 64 operations applies to batches from tools, providers and rooms. The author's own edits go through `ProjectSnapshot::edit` with the same validation and no operation limit, so a large selection stays one undo step.

| Operation | Fields and effect | Availability |
| --- | --- | --- |
| `spawn_entity` | New `entity` and `data` containing name, shape and transform. Reject duplicate IDs. | Local replay |
| `update_transform` | Live `entity` and a complete replacement `transform`. | Local replay |
| `delete_entity` | Live `entity`. Validate remaining references and retire the ID in the full model. | Local replay |
| `set_material` | Replace the target's `color` with three finite sRGB components in [0, 1]. | Local replay |
| `set_lighting` | Replace the project sun's angles, illuminance and linear color. | Local replay |
| `attach_physics` | Set an allowed rigid body and collider descriptor for a live entity. | Planned |
| `add_trigger_rule` | Attach a typed rule with a client-assigned stable rule ID. | Planned |
| `edit_project_file` | Replace a virtual text entry with checked content and a base file revision. | Planned |

The reducer stages changes in an ordered map of touched IDs. Reads see prior writes in the same batch, including deletions. Reject empty or oversized batches, stale revisions, bad transforms, invalid names, missing targets and revision overflow. Advance the revision once after all operations pass. A failure discards the overlay. Replay has no clock reads, randomness, physics steps or network access. Stable key order and absolute values make two replicas with the same starting snapshot and ordered batches converge. [Replay tests](../crates/rengine_core/tests/replay.rs) compare the serialized results.

### Authority, concurrency and undo

Use a single sequencer per room. This favors straightforward validation of multi-object edits and explicit conflict handling. Offline multi-writer merging is outside v1.

1. Receive `Submit(OpBatch)`. Verify admission, membership, role, message size and retry identity. Look up `(project, actor, batch_id)` before checking the base revision. Return the original commit for an identical retry and reject token reuse with different content.
2. Check leases and the current revision. Stage operations, cross-references, file quotas and inverse data together. Reject the entire batch on any conflict. Author edits against the last committed state and keep unacknowledged previews separate.
3. Record the accepted batch, its inverse, revision and retry result in one room transaction. Publish `Committed(revision, actor, batch)` only after commit. Keep one in-flight submission per editor initially. The submitter also consumes the ordered commit stream.
4. Apply only the next revision. Ignore already applied commits. On gaps, request the missing range or a replacement snapshot. A rejection removes the preview and preserves the user's draft. Refresh stale edits for review before issuing a new batch ID.
5. Undo targets the author's most recent eligible commit. Capture prior values before each write and replay inverses in reverse order. A deleted entity needs its whole record, references and reserved ID. An overwritten note needs its previous bytes or prior absence. Check that intervening edits have left every touched field and dependency intact. Otherwise return a conflict. Undo and redo each append a fresh atomic revision. They never rewind a peer's history.

## 3. Joining, synchronization and presence

### Transport and snapshots

`CollabTransport` is the UI-facing port. [RoomOutbox](../crates/rengine_collab/src/lib.rs) uses bounded Tokio `try_send` for edits. Full or closed queues return the original batch to the caller. A separate single-slot queue replaces stale poses. Enqueueing is never an acknowledgement.

The first network adapter will use a TLS WebSocket for authenticated room messages and a bounded, lower-priority presence stream. A loopback test may use a local socket. Encode versioned JSON envelopes with a message kind, session, project ID and typed payload. Keep large assets off the interactive stream. Bound message length before parsing, enforce aggregate room quotas and reject incompatible protocol versions before allocating project resources.

```mermaid
sequenceDiagram
    participant A as Editor
    participant S as Room authority
    participant B as Existing peer
    A->>S: Join(code or invite, supported versions)
    S-->>A: Welcome(session, project, roster, head R)
    S-->>A: Snapshot at R and manifest
    B->>S: Submit(batch based on R)
    S-->>B: Committed(R+1, batch)
    A->>S: Fetch missing blobs and verify snapshot
    S-->>A: Required blobs and commits after R
    A->>S: Ready(last contiguous revision)
    S-->>A: Live stream
```

- **Create and join.** The host publishes one validated project. A short-lived code or invite grants admission according to room policy. Rate-limit attempts and expire revoked codes. Assign the authenticated session a role, participant UUID, display name and distinguishable color. Never use a provider credential for room authentication.
- **Consistent cut.** Subscribe to the revision log while taking snapshot R. Buffer subsequent commits until the joining editor has validated a staging copy, including the required assets, rules and files. Apply the contiguous tail and swap the complete model at a frame boundary. Enable edits only after catch-up. If the retained tail is insufficient, restart with a newer snapshot.
- **Reconnect.** Present the last applied revision and outstanding retry IDs. Resume from the log or replace from a fresh snapshot. Hold new writes until pending outcomes are reconciled. Never install a partial project.
- **Shared files.** The project owns a virtual map of canonical relative keys, revisions and content. Reject absolute paths, traversal, drive prefixes, links, ambiguous separators and collisions. Use expected-revision replacement for v1. On concurrent edits, show the local draft and committed version for resolution. Text and scene changes in one batch share a commit boundary.

### PresencePacket and leases

[Example packet](examples/presence.json) and [outbox test](../crates/rengine_collab/tests/outbox.rs) specify the initial payload. The roster carries names and colors so high-frequency packets stay small.

| Field | Type and validation |
| --- | --- |
| `participant` | Session UUID, checked against the authenticated sender. |
| `sequence` | Increasing `u64` within the session. Discard stale duplicates. Reconnect with a new session before wraparound. |
| `camera_position`, `camera_rotation` | World position and unit quaternion in the scene conventions. |
| `cursor` | Optional world-space hit point. Hide it when absent. |
| `selected` | Optional live `EntityUid`. Clear stale selections on deletion. |
| `ai_region` | Optional axis-aligned box with bounded world `min` and `max`. Require component-wise `min <= max`. |

Sample each participant at up to 20 Hz initially. Use receiver monotonic timestamps and a short interpolation buffer, initially 100 ms. At render time bracket the display time between samples, clamp the fraction to [0, 1], lerp positions and shortest-arc slerp orientations. Hold the newest pose briefly if a sample is late. Fade stale markers after two seconds and remove them on departure. Render independently of packet cadence with a 60+ FPS target. Measure frame time on target hardware before making performance claims.

Draw camera frusta, cursor markers and selected-object outlines in roster colors. Project a label anchor with the view-projection matrix, reject anchors behind the camera or outside the clip volume, convert normalized coordinates into the central panel rectangle and account for pixels per point. A name click eases the local camera toward the participant's focus. Follow mode samples the moving target until local input or disconnection cancels it. Display an AI work box and the author's name only during a live job.

Selection and drag request a short server lease, initially three seconds with one-second renewal. An atomic grant identifies the owner, resource, lease generation and expiry. A competing editor sees the owner's color and can still inspect. The authority rejects conflicting writes while the lease is valid. Renewals and releases require the current generation. Release on deselect, completion, disconnect or expiry. A presence message alone never grants permission.

## 4. Local AI and scene tools

### Credential boundary

Each editor selects its own [provider](../crates/rengine_ai/src/provider.rs). The connection dialog offers ChatGPT through Codex, OpenAI API, Anthropic, Google Gemini, OpenRouter, Ollama and configurable OpenAI-compatible endpoints. It verifies credentials and model availability using read-only requests before storing a connection. A model may still lack tool support. Loopback endpoints may omit a key.

Persist keys and credential-bound endpoints only in the OS credential store through `keyring`, scoped by the local account and provider. If the store is locked or unavailable, return a sanitized error and keep the integration disabled. Do not fall back to files, environment exports, logs or room storage. A per-user worker owns secrets only while needed. Never derive debug output or serialization for credential-bearing types. Strip secrets, URLs, headers and response bodies from diagnostics, including nested error chains.

Only the initiating device sends provider HTTP requests. Bind a credential to its explicitly selected origin, require HTTPS for remote endpoints and disable cross-origin redirects. Permit cleartext only for a user-selected loopback service. A shared project cannot change an endpoint or select an account. Send minimal approved scene context, never the whole working directory. Treat retrieved file content and model output as untrusted input. The room can receive a validated edit and optional coarse work region. It receives no request transcript, raw provider payload or authentication information.

[Codex app-server](https://developers.openai.com/codex/app-server/) handles browser authorization, session renewal and logout in a private per-profile CODEX_HOME with the OS keyring required. The client uses stdio, omits API key overrides, and starts each approved chat turn with an ephemeral read-only thread in an isolated working directory. Shell and web search are disabled. REngine sends its bounded chat projection, validates proposals locally and stages them for review. The server’s own context overhead is outside the local estimate. Codex model and usage data come from model/list and account/rateLimits/read. Missing usage stays unknown.

The API catalog uses authenticated GET requests to the configured models resource, including Anthropic cursor pagination and OpenRouter’s user-filtered models/user resource. Chat history, tools and project data are excluded. In-memory snapshots are scoped to a profile UUID. Previewing an unsaved form uses a fresh nonce when the key or endpoint changes. Late responses cannot select a profile or change a chat.

### Account data and recovery

[Orca](https://github.com/stablyai/orca), its [usage view](https://orca.dev/docs/agents/usage-tracking), [account switching](https://orca.dev/docs/agents/codex-hot-swap) and [settings](https://orca.dev/docs/settings) informed the interaction design. REngine uses its own OS credential slots and never imports another application’s session. Local profile IDs, names, models, order, preferences and sanitized observations live under the editor's accounts directory. Old provider slots remain accessible via Use saved. A profile switch clears consent before the next chat submission. A reset timer can recheck a profile and resume one explicitly approved chat request. It cannot change a plan, replenish credits or initiate a Meshy job.

[OpenRouter](https://openrouter.ai/docs/api/reference/limits) can report key usage and enforced budgets through GET /key and account credits through GET /credits when authorized. [OpenAI](https://developers.openai.com/api/docs/guides/rate-limits) and [Anthropic](https://platform.claude.com/docs/en/api/rate-limits) expose request and token rate buckets. UTC timestamps are formatted in local time. A rate bucket is independent of billing. [OpenAI error codes](https://developers.openai.com/api/docs/guides/error-codes) distinguish spend limits from temporary throttling. Unsupported metrics and unknown resets stay unset.

Only a confirmed quota rejection enters backup selection. Automatic targets are explicitly nominated OpenAI, Anthropic or Gemini profiles from a different service. Routing through an arbitrary endpoint cannot establish provider independence. The editor checks candidates in order. A cross-provider continuation always requests approval. The rejected message and attachment IDs remain in their thread. An authorization outside the transcript binds one scheduled send to that message, profile and configuration. A durable exclusive claim prevents two windows from submitting the same continuation. An interruption after claiming can require manual review. No ambiguous transport failure is replayed.

Pine Ridge uses pre-authored IDs for its starter entities, so a clean reopen preserves the scene fingerprint. Unsaved modifications must be restored before the corresponding continuation can run. Meshy checkpoints retain a local grant ID across OAuth token refreshes. A different grant cannot resume those jobs. Older remote checkpoints without verified ownership must be checked in the original Meshy account. A local cached model can still be imported without a new paid job.

### Project chat

The [chat coordinator](../crates/rengine_runtime/src/studio/chat.rs) atomically saves plain-text transcripts in the local application data directory. Each project uses its document UUID. The migrated built-in workspace retains the `pine-ridge` key. The reader accepts legacy arrays of transcripts and the current archive with per-thread summaries and project preferences. A 64 MiB file guard reports a storage warning without evicting messages. A load failure keeps the original file intact and shows a warning. Drafts, provider verification and sharing approvals expire with the window. Restoring chat cannot replay a command.

The [settings store](../crates/rengine_runtime/src/studio/settings.rs) validates typed personal and project preferences, stages both files and replaces each file atomically. It does not store credentials or server URLs. A conversation stores an optional provider, exact model ID and reasoning level. A missing override follows the project. Saving an override does not authorize sending data. The runtime binds consent to the session and provider, rechecks the target, revision and selection on approval, and clears permission on account replacement, removal or explicit revocation.

The [reasoning allowlist](../crates/rengine_ai/src/provider/reasoning.rs) drives the UI and the request validator. Auto omits the parameter. Direct OpenAI Chat Completions uses `reasoning_effort` with low, medium, high and, on [GPT-5.2](https://developers.openai.com/api/docs/models/gpt-5.2) and compatible allowlisted models, xhigh for Ultra. [GPT-5.1](https://developers.openai.com/api/docs/models/gpt-5.1) stops at high. For [tool calling on Chat Completions](https://developers.openai.com/api/docs/guides/migrate-to-responses), GPT-5.4 variants only expose the default with tools. The editor uses text-only mode for the listed GPT-5.5 and GPT-6 models on this endpoint. See the [deployment checklist](https://developers.openai.com/api/docs/guides/deployment-checklist). Direct [Claude Sonnet and Opus 4.6](https://platform.claude.com/docs/en/build-with-claude/effort) use `output_config.effort` with low, medium, high or max for Ultra. Routed, custom and unknown IDs omit explicit effort. Loopback tests inspect the serialized POST bodies.

The active provider slot contributes its full conversation or a compacted prefix plus subsequent entries. Local cancellation notices are excluded. Historical entity IDs are checked against the current snapshot. Selection, pinned objects and prior references take priority over other objects. Imported meshes contribute metadata only. The model sees a distinction between previews, dismissed proposals and applied edits.

The [context meter](../crates/rengine_ai/src/provider/context.rs) estimates one token per three UTF-8 bytes using the same scene, attached skills, loaded schemas and message projection as the transport. The estimate excludes account balances. Known direct model IDs use published windows from [OpenAI GPT-5 mini](https://developers.openai.com/api/docs/models/gpt-5-mini), [GPT-4o](https://developers.openai.com/api/docs/models/gpt-4o), [GPT-4o mini](https://developers.openai.com/api/docs/models/gpt-4o-mini) and [Anthropic](https://platform.claude.com/docs/en/models/overview). Other endpoints default to an adjustable 32,768-token assumption. By default the request reserves up to 8,192 tokens or one fifth of a smaller model window. A custom reply budget is clamped to half the active model window. The slider stops at the maximum safe whole percentage.

The [runtime preflight](../crates/rengine_runtime/src/studio/context.rs) runs before sending and can also run offline by command. Local extraction retains the last four provider entries, all user requirements, tool records, object references, approval scope and character checkpoint information. The summarizer selects assistant excerpts and decision sentences from the original transcript each time. A tighter second pass can shorten narrative text. A failed candidate leaves the old summary intact and blocks the send. Job submission, resumption and approval stay separate from summary generation.

The [stream decoder](../crates/rengine_ai/src/provider/stream.rs) forwards incremental text to the panel while accumulating tool arguments. The transport accepts server-sent events and complete JSON replies. An incomplete stream cannot stage an edit. Stopping a turn drops its receiver and cancels the worker. Applied changes and undo or redo appear as expandable tool results.

### Tool-calling contract

The normative [JSON Schema, draft 2020-12](scene-tools.schema.json) defines the exact shape, limits, argument types and eight allowed tools. [The complete example](examples/scene-tools.json) starts from the gate placeholder created by [the batch fixture](examples/op-batch.json). It replaces that placeholder with a kinematic gate that rises when a nearby player presses E. A smaller valid proposal changes its color.

```json
{
  "calls": [
    {
      "tool": "set_material",
      "arguments": {
        "entity": "91d957aa-eaac-43a9-85b4-1bffa6df90ad",
        "base_color": [0.28, 0.12, 0.04]
      }
    }
  ]
}
```

| Tool | Required arguments |
| --- | --- |
| `spawn_entity` | `alias`, `name`, `shape`, `transform` |
| `update_transform` | `entity`, `transform` |
| `set_material` | `entity`, `base_color` |
| `set_lighting` | `azimuth_degrees`, `elevation_degrees`, `illuminance_lux`, `color` |
| `attach_physics` | `entity`, `body`, `collider` |
| `add_trigger_rule` | `entity`, `trigger`, `condition`, `action` |
| `edit_project_file` | `path`, `content` |
| `delete_entity` | `entity` |

1. Normalize each provider's tool-call representation to the closed `calls` envelope. Cap the complete response at 256 KiB and 64 ordered calls. Reject duplicate keys, truncated streams, malformed JSON, unknown tools, undeclared fields and schema failures before executing anything.
2. Resolve references left to right. A new alias such as `@gate` is unique to one proposal and must be declared before use. The editor replaces it with a fresh UUID v4. Existing IDs must refer to accessible live objects. Reject dangling references, invalid geometry, non-unit rotations, incompatible bodies, invalid rules and excessive aggregate project growth.
3. Allow note edits only under the schema's `notes/*.txt` grammar, up to 4,096 Unicode code points per note. Notes are inert virtual data. No tool may invoke a shell, generate executable project files, compile Rust, load plugins or access host paths. Rules use an allowlist of events, predicates and actions.
4. Bind the proposal to the revision captured at request time. Validate roles, leases, file preconditions and the entire staged result again at commit. Submit one `OpBatch` through the manual edit path and create one undo entry. Cancellation, provider failure, validation failure or conflict clears the work region and leaves the committed scene intact.

[Offline schema tests](../crates/rengine_ai/tests/schema.rs) cover the complete target schema. Phase 2 exposes five scene tools to providers, covering creation, transforms, colors, lighting and deletion. The runtime rejects operations for physics, triggers and text files until those features exist. The [wire adapter](../crates/rengine_ai/src/provider/wire.rs) includes the prompt, recent conversation and optional selection, sun and up to 128 objects. The transport bounds SSE traffic to 2 MiB and a complete JSON reply to 256 KiB. The validator rejects duplicate keys, incomplete calls, unknown fields and unsatisfied references before replaying on a private copy.

### Asset jobs and account consent

The [asset request schema](asset-tools.schema.json) admits one operation at a time. A model can propose `meshy_generate` with a description or `blender_model` with a preset, height and triangle ratio. Mixing an asset request with scene edits fails validation. The editor presents the input before starting a model-proposed job. The author may also use either tool directly.

- **Meshy.** [Meshy Remote MCP](https://docs.meshy.ai/en/api/remote-mcp) supports browser sign-in. The [native client](../crates/rengine_ai/src/meshy/oauth.rs) verifies the resource and issuer metadata, registers a public client and uses authorization code flow with S256 PKCE. The loopback callback checks host, state and issuer, then closes. A successful read-only balance check precedes credential storage. Only the Meshy MCP endpoint receives its access token as a bearer credential. The editor refreshes authorization from the OS store and attempts server revocation on disconnect.
- **Cost control.** The editor asks separately for generation, refinement, rigging and download approval. Retrying a generation in the same session reuses its UUID. A polling failure can be resumed without resubmission. Stopping the worker drops local interest. It cannot reverse a remote charge, download allowance or accepted task. The library presents up to 24 compatible completed items from the returned page. Signed HTTPS downloads are restricted to `assets.meshy.ai` and carry no account header.
- **Blender.** The [worker](../crates/rengine_assets/src/blender.rs) runs the installed executable in a fresh temporary directory with a fixed embedded script. REngine chooses file paths and passes only validated parameters. The bridge uses factory settings, offline mode, disabled auto-execution and a time limit. These flags are defense in depth. They do not provide OS process isolation. A selected mesh is decoded and re-exported as geometry before Blender reads it. No project-supplied script or open Blender document participates.
- **Import.** Decode self-contained static GLB triangles with embedded PNG or JPEG base-color textures. Reject external references and unsupported inputs. Each file is limited to 64 MiB. The session retains up to 32 models, 256 MiB of source blobs and 512 MiB of decoded mesh and image data. Preserve assets referenced by history so redo never repeats an external job. Project previews use local bounds for imported mesh picking.

The [coordinator](../crates/rengine_runtime/src/studio.rs) owns one foreground request and a separate Tokio runtime. It polls a one-shot receiver without waiting on the UI thread. A provider result targeting an outdated project fails. If a completed asset arrives late, the author can stage its local copy against the new revision. A staged project drives the inspector and viewport in read-only mode. Apply checks the captured revision again and creates one history entry. Discard restores the camera and drops unreferenced buffers. Local history retains up to 128 entries and records prior values only for affected fields. Undo and redo use fresh batch IDs and increasing revisions.

### Playable character workflow

The active provider can return a single `meshy_generate` call with `playable: true`. The [character coordinator](../crates/rengine_runtime/src/studio/character.rs) orchestrates the following skills. The provider supplies the appearance text. The editor owns all task handles, file paths, approvals and asset identities.

| Skill | Input and result |
| --- | --- |
| Model and texture | [Meshy](../crates/rengine_ai/src/meshy.rs) creates a full-body text preview and refines the completed task. Each submission uses a separate request ID. |
| Rig and animate | Request [Meshy rigging](https://docs.meshy.ai/en/api/remote-mcp) on the textured task. Use a Mixamo skeleton when the advertised schema allows it. The **Local rig** option fits a symmetric A-pose with height-based weights from the textured GLB. |
| Import and retarget | The [importer](../crates/rengine_assets/src/model.rs) checks embedded base color, indices, joint hierarchy, inverse binds, finite values and skin weight sums. The [animation system](../crates/rengine_assets/src/character.rs) retargets four procedural clips to the bind pivots. It uses one body and paired upper and lower arms and legs. Hands and feet follow the distal bones. |
| Place and control | Search for clear space near the Pine Ridge trail. Stage the spawn in an atomic preview and bind the [player](../crates/rengine_runtime/src/session/player.rs) to its disposable Play copy. The upright cylinder slides against static object bounds and stays inside the meadow. Use camera-relative input, 1.6 m/s walking, 4.2 m/s running and a gravity-driven jump. The controller owns translation. Idle, Walk, Run and Jump blend in place at fixed ticks. |

Supported input is an upright Y-up, +Z-facing textured humanoid with a single skin, recognizable left and right limb names and up to four influences per vertex. The player is scaled to 1.75 m. The local fit targets relaxed humanoid A-poses. Costumes and unusual proportions can need manual rigging. The engine samples its own clips and does not play arbitrary embedded glTF animation tracks. The renderer updates vertex positions and normals while retaining immutable bind data and material buffers.

Approval creates a local JSON checkpoint per character under `REngine/characters` in `LOCALAPPDATA`, `XDG_DATA_HOME` or `~/.local/share`. Files include the description, current step, request ID, remote task handles and stable asset and entity IDs. No credentials or signed download links enter the checkpoint. The downloaded GLB is stored alongside it. Each file uses an atomic replacement. Resume polls an accepted task or reviews the remaining charge. An uncertain submission keeps its request ID. A reported terminal failure starts a fresh ID for that step only. Downloaded characters can be staged again offline. Deleting the corresponding local files removes the cache. On save the editor copies committed GLB data into the project's assets folder.

[Offline integration tests](../crates/rengine_runtime/src/studio/character/tests.rs) use the original [Trail Bot fixture](../crates/rengine_assets/tests/fixtures/trail-bot.glb) to exercise checkpoint recovery, preview, history and Play. The optional `native_gpu_character` test checks rendered frame differences on a real adapter.

## 5. Native runtime and center viewport

### Window lifetime

The runtime implements [winit ApplicationHandler](https://docs.rs/winit/0.30.13/winit/application/trait.ApplicationHandler.html). Window lifetime and project mode are independent. A suspended application retains the open project.

| State and event | Transition |
| --- | --- |
| `Suspended` + `resumed` | Create a window here only. Wrap it in `Arc<Window>`. Pass an owned clone to `Instance::create_surface` to obtain `Surface<'static>`. Enter `Active`, start device setup on a worker and accept only a completion matching the current window ID. Ignore duplicate resumes. |
| `Active` + `Resized` or scale change | Cache physical dimensions. Skip surface configuration and acquisition at zero size. On a nonzero size, reconfigure and recompute viewport pixels, aspect and pointer mapping. |
| `Active` + `RedrawRequested` | Process the frame even when egui consumed input. Skip presentation if minimized. |
| Any state + `suspended` | Cancel outstanding setup, invalidate its generation and drop surface-bound resources. Retain the project. Reset the frame clock on resume. |
| Any state + `CloseRequested` | Stop accepting input, initiate worker cancellation, release native resources and exit. |

Process lifecycle events unconditionally. Route pointer, keyboard and text input through egui before applying unconsumed navigation and selection gestures. Keep the window and surface in owned fields without self-references. Ignore stale async completions after suspension or close.

### Frame order

1. Drain a bounded amount of ready worker output and apply committed changes at a frame boundary. Collect egui input. Lay out the top Edit/Play, room and AI account controls, left hierarchy and project files, right inspector, bottom chat and central viewport. Expose each action only when its backend exists.
2. Determine the visible viewport rectangle in physical pixels. Project pointer coordinates relative to this rectangle. Use the inverse view-projection matrix for picking. Keep orbital and fly controls confined to viewport focus. A drag previews a transform locally and commits one edit on release.
3. Extract immutable render inputs. Draw a depth-tested grid, primitives, directional lighting and participant overlays to an off-screen `Rgba8Unorm` color texture with `RENDER_ATTACHMENT | TEXTURE_BINDING` usage and a matching depth target. Resolve multisampling before sampling. Keep the surface format separate from the egui texture format.
4. Register the view with [egui-wgpu](https://docs.rs/egui-wgpu/0.33.3/egui_wgpu/struct.Renderer.html#method.register_native_texture) on the same device. Reuse the texture ID across frames. Recreate the attachments only when dimensions or the device change. Retire old registrations after their last queued use. The central panel displays the texture without CPU readback.
5. Upload egui texture deltas, tessellate with the current scale, update buffers and encode the UI pass after the scene pass. Submit in order, present exactly once and free retired textures.
6. Handle `SurfaceError::Lost | SurfaceError::Outdated` by skipping that frame, reconfiguring at the latest valid size and scheduling a redraw. Recreate an invalid surface if recovery fails. Skip timeouts, report repeated backend errors and shut down gracefully on unrecoverable memory exhaustion. Never unwrap surface acquisition.

### Desktop implementation

The [starter project](../crates/rengine_runtime/src/starter.rs) uses the same reducer as manual edits. Slash-separated names form display folders with no effect on the transforms. Parent links are separate and part of the scene. In Edit mode the runtime extracts committed objects directly into an instance list and overlays the current drag preview. In Play it extracts from a disposable ECS world. When a playable character is present it takes movement input. Otherwise the arrow keys move the selected copy. A fixed system animates the campfire. In the collection template a player sphere, pickup rules and the finish gate interact in the fixed-step simulation. A collected object disappears for that round. Stopping discards the score and temporary transforms.

### Editor interaction

- **Selection and families.** One object is primary and others can join it. Moving, hiding, locking, duplicating and deleting act on the selected objects and their descendants in one undo step. Dissolving a group removes only its shapeless parent. A locked object refuses the whole edit.
- **Markers.** Groups, cameras, lights and HUD texts have a place and no shape (`Components::marker`). The renderer skips them. The [marker module](../crates/rengine_runtime/src/interaction/marker.rs) draws a fixed-size symbol and tests clicks in screen space. Picking rays and drops pass through. The scene panel reserves a layer above the 3D image and below its toolbar for symbols, handles and hints.
- **Handles.** The [gizmo](../crates/rengine_runtime/src/interaction/gizmo.rs) offers arrows, rings and scale boxes in world or object axes. A drag is a local preview with a readout that the inspector follows. Release commits one edit and Escape cancels. Snapping uses 0.25 m, 15° and 0.25 m.
- **File drops.** The [drop router](../crates/rengine_runtime/src/frame/cargo.rs) sends a native or catalog drag to exactly one target: catalog, scene or chat. A refused drop names one reason while hovering and after release. Windows sends no pointer events during a drag from another application, so the runtime reads the cursor position itself. The [library](../crates/rengine_runtime/src/library.rs) decodes up to 32 dropped files one after another on a worker, with immediate cancel and one summary.
- **Focus and pointer.** The window focus is read for every frame, since its event can arrive before the interface exists. The window keeps drawing during an import or a drag without focus. The [capture module](../crates/rengine_runtime/src/application/capture.rs) owns the cursor lock for Fly and turns absolute pointer positions into movement. It also supplies the position of a pointer that returns to the very same pixel, which winit 0.30 does not report.
- **Unsaved work.** The open scene is compared with the saved one whenever the revision changes. Undoing every edit leaves nothing to save.
- **Language.** English sentences are the source text and [locale.rs](../crates/rengine_ui/src/locale.rs) holds the Turkish ones. Runtime messages travel as `Notice` values and are translated when drawn. Tests fail when a runtime message has no translation or the font lacks a character.
- **Playable ground.** The player stays on the outline of the pieces below it, including turned and round ones. A scene without a finish ends with its last coin.

### Offline projects

The [project manager](../crates/rengine_runtime/src/projects.rs) reads the original flat snapshot or its versioned extension in `scene.json`. The extension adds project identity, display name, campfire IDs and digests for `assets/<uuid>.glb`. Local credentials, settings, account records, the recent list and transcripts stay outside the document. The editor checks for conflicting writes under a file lock before replacing the scene. Missing or damaged meshes retain their IDs and render as red placeholders. Opening and saving run on the window thread. Removing a catalog entry leaves its `assets/<uuid>.source` file on disk.

The project selector draws on [Unreal’s project workflow](https://dev.epicgames.com/documentation/en-us/unreal-engine/create-your-first-project-in-unreal-engine). The starter and its event list take inspiration from [Godot’s first 3D game](https://docs.godotengine.org/en/stable/getting_started/first_3d_game/index.html) and [GDevelop’s events editor](https://wiki.gdevelop.io/gdevelop5/interface/events-editor/).

The [camera controller](../crates/rengine_runtime/src/interaction.rs) casts a ray from panel-local coordinates, transforms it into each primitive's local space and compares intersections in world distance. Handles take precedence over symbols and symbols over surface hits. A successful drag emits a single edit on release. The [renderer](../crates/rengine_render/src/lib.rs) groups instances by primitive mesh, renders a directional shadow map, then resolves the multisampled scene and outlines visible selected pixels. The editor stores display colors as normalized sRGB. The shader performs lighting in linear space. The AI adapter converts linear tool colors to sRGB before constructing a material operation.

## 6. Edit, Play and persistent data

```mermaid
stateDiagram-v2
    [*] --> Edit
    Edit --> Preparing: Play at committed revision R
    Preparing --> Play: World and assets ready
    Preparing --> Edit: Failure or cancellation
    Play --> Edit: Stop or simulation error
```

**Edit.** The project is authoritative. Build a local ECS projection and resolve asset IDs into typed `Handle<T>` values for textures, meshes, sounds and materials. A handle includes its pool identity and slot generation. Invalid or foreign keys return an error. Hold immutable asset data across frames as needed. Never share mutable component storage between the authoring and play worlds.

**Preparing.** Capture a consistent revision R and camera state. Resolve required content, instantiate a fresh ECS world, build the ID maps, configure Rapier and initialize trigger state. Prepare Kira audio independently. Keep the authoring project intact on startup failure. Room commits continue updating the edit model.

**Play.** Use an independent world fixed at R. A monotonic elapsed interval is clamped to 250 ms before accumulation. Multiply elapsed time by 60 and spend one scaled second per tick. This gives exact 60 Hz accounting, a maximum of 15 catch-up steps per frame and a preserved fractional remainder. Reset elapsed time after a suspension. Interpolate render poses from the last two completed ticks.

Order input edges, trigger evaluation, kinematic targets, physics, pose synchronization and audio events explicitly. Independent systems may run in parallel. Consume a key edge once even if a frame produces several ticks. A rule fires on `key_pressed`, checks `player_within` and applies `move_to` to its owning entity. Enforce a finite action budget per tick. Runtime poses, audio events and contacts stay local. Project replay does not depend on deterministic floating-point physics across machines.

**Stop or failure.** Discard simulation bodies, rule state, active sounds and the Play world. A failed system returns a typed error and prevents future ticks. Already running independent systems may have changed that disposable world. Restore the editor camera, resolve still-live selections and show the latest committed project, including remote changes received during Play. A playtest never writes back automatically.

**Persistence, Phase 4.** Save a versioned RON envelope from a consistent committed snapshot. Write to a temporary sibling, flush and atomically replace where supported. Validate schema, quotas, references and asset digests in staging on load. Complete migrations before swapping projects. On failure preserve the last valid project. A connected client must request explicit room-level replacement before a local load can affect other users.

## 7. Scheduling and verification

The desktop thread owns winit, egui and presentation. Background Tokio tasks own HTTP, networking, timeouts and cancellation. Move blocking OS credential operations, file I/O and expensive parsing to bounded worker jobs. Poll ready messages with non-blocking APIs under a frame budget. Never wait on a socket, task join, credential lookup or full channel on the UI thread. On overload coalesce presence, retain pending edits and report backpressure. Large snapshots are assembled off-thread and installed by ownership transfer.

| Phase | Verification beyond formatting, Clippy and workspace tests |
| --- | --- |
| 0 | Replay fixtures, atomic rollback, generation safety, scheduler errors, queue saturation, schema validation and shared GPU types. |
| 1 | Open a real window, select and move a primitive, resize through zero, recover from lost surfaces, suspend and resume. |
| 2 | Use mock providers and a test vault. Confirm cancellation, single-step undo/redo and absence of secret sentinels in errors, files, logs and outgoing room messages. |
| 3 | Exercise simultaneous edits, late joins during changes, lease expiry, stale packets, retry deduplication and reconnect gaps. |
| 4 | Run two clients against a loopback room, compare committed snapshots after shared edits, verify RON round trips and prove Play leaves authored state unchanged. |

The contribution guide lists the [local quality gates](../CONTRIBUTING.md#local-checks). Runtime latency and frame-rate goals require measurements once the interactive paths exist.
