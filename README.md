# REngine

[![CI](https://github.com/SametEge/REngine/actions/workflows/ci.yml/badge.svg)](https://github.com/SametEge/REngine/actions/workflows/ci.yml)

REngine is an open-source Rust engine for building games in a native 3D editor. Manual edits and reviewed AI proposals share the same scene operations and undo history.

**Phase 2 · AI tools and model import.** Start in Pine Ridge, a campsite built from 83 editable primitives. Ask a connected model to change the lighting, generate an asset with Meshy or build a mesh in a private Blender workspace. Review the result in the viewport before applying it. Projects, imported geometry, history and drafts live in memory and are discarded when the window closes. Saved connections use your operating system's credential store.

![Pine Ridge in REngine with the supply crate selected, a live 3D viewport, the scene tree and the transform inspector](docs/pine-ridge.jpg)

## Getting started

Install [Rust stable](https://rustup.rs/) with Cargo, rustfmt and Clippy. On Windows, use the MSVC toolchain with the C++ build tools and Windows SDK. The x86-64 MSVC target uses Rust's bundled LLD linker. On Ubuntu 24.04, install the native dependencies first.

```sh
sudo apt-get update
sudo apt-get install -y pkg-config libasound2-dev libssl-dev libxkbcommon-dev libwayland-dev libx11-dev
```

Clone the repository and run the checks from its root.

```sh
git clone https://github.com/SametEge/REngine.git
cd REngine
rustup component add rustfmt clippy
cargo check --workspace --locked
cargo test --workspace --locked
```

Launch the editor on a desktop with a compatible graphics adapter.

```sh
cargo run --locked -p rengine_editor
```

## Try the editor

| Task | Controls |
| --- | --- |
| Navigate | Right-drag to orbit, middle-drag to pan, wheel to zoom. Hover the scene and use WASD to fly, Q/E for height and Shift for speed. |
| Select and frame | Click a primitive or hierarchy item. Double-click to frame it, or press F over the viewport. The curved arrow resets the camera. |
| Move | Drag the object across the XZ plane or drag a colored axis handle. Escape cancels the drag. |
| Edit | In Inspector, drag a numeric field or click to type a position, rotation in degrees or scale. Use the color picker or palette to change the material. |
| Add or remove | Open **+** in Scene or **Primitives** in Project Files. Use **Delete object** or press Delete over the viewport. |
| Inspect | Open **scene.json** for a read-only view of the committed project. The grid button toggles the ground reference. |
| Play | Select an object and press **Play**. Arrow keys move its test copy. **Stop** or Escape restores the authored scene and camera. |
| History | Choose **Undo** or **Redo**, or press Ctrl+Z and Ctrl+Shift+Z. Each approved proposal is one edit. |

## Connect AI and 3D tools

**Scene** — Open **AI Account → AI provider**. Select OpenAI, Anthropic, Gemini, OpenRouter, Ollama or an OpenAI-compatible endpoint. Enter a tool-capable model ID and any required API key. Choose **Test & save** or **Use saved**. A read-only access check verifies the account and model. Local endpoints can use HTTP on loopback and omit the key. On Linux, unlock a Secret Service keyring first.

Try “Move the selected crate one meter to the left and light the campsite with a warm sunset.” **Send** shares the prompt, selection, sun and up to 128 object descriptions with the active provider. Its usage charges may apply. **Draft** keeps the text in this window. Review **Details** and choose **Apply** or **Discard**. Responses must contain supported tool calls.

**Meshy** — Open **AI Account → Meshy → Connect Meshy**. Approve REngine in your browser. The editor checks the balance through [Meshy's hosted MCP server](https://docs.meshy.ai/en/api/remote-mcp). Use **My models** for existing assets or **New model** to describe a mesh. Generation and optional texturing each require approval to spend credits. **Download GLB** can use your plan allowance. Stopping local tracking leaves accepted remote jobs running. Resume in **Setup**. Disconnect in the editor or revoke access under Meshy's Authorized Apps.

**Blender** — Use **AI Account → Blender → Check installation** with Blender 4.2 or newer and its [glTF exporter](https://docs.blender.org/manual/en/latest/addons/scene_gltf2.html). For a nonstandard install, set `RENGINE_BLENDER` to the absolute path of the Blender executable before launch. In the bottom **Blender** tab, choose **barrel**, set height and the fraction of triangles to retain, then choose **Preview**. Use **selected** to process a copy of an imported model. The editor starts a separate background workspace. Your open Blender document stays untouched.

Both asset tools are available independently and through requests to a connected scene model. The model can propose a job. Only the editor can run a reviewed operation. Import supports static GLB triangles with embedded PNG or JPEG base-color textures. [Integration details and limits](docs/ARCHITECTURE.md#asset-jobs-and-account-consent) cover credentials, cancellation and history.

![Preview of a 1.2-meter barrel generated locally in Blender, with Apply and Discard controls](docs/blender-preview.jpg)

**Room** reports the local session. The server binary reports its protocol version without opening a listener. Shared projects are planned for Phase 3.

Default workspace tests use local HTTP fixtures and a test vault. They require no paid account, GPU or Blender installation. Run the optional hardware and Blender checks separately.

```sh
cargo test --locked -p rengine_render native_gpu_viewport -- --ignored --nocapture
cargo test --locked -p rengine_assets -p rengine_runtime -- --ignored --nocapture
```

## Explore the foundations

| Area | What to try |
| --- | --- |
| Scene replay | Read the [gate example](docs/examples/op-batch.json) and run `cargo test -p rengine_core --test replay` to check replay, stale revisions and rollback. |
| Simulation and assets | Run `cargo test -p rengine_ecs -p rengine_assets` to exercise the 60 Hz schedule, frame clamp and generational handles. |
| Scene tools | Compare the [proposal](docs/examples/scene-tools.json) with its [JSON Schema](docs/scene-tools.schema.json) and run `cargo test -p rengine_ai --test schema`. |
| Collaboration | Run `cargo test -p rengine_collab --test outbox` to see how a slow worker affects edits and [presence](docs/examples/presence.json). |

[Architecture](docs/ARCHITECTURE.md) describes crate dependencies, the protocol, trust boundaries and the Edit/Play lifecycle. [Contributing](CONTRIBUTING.md) covers local verification and review.

## Roadmap

| Phase | Deliverable |
| --- | --- |
| 0 | Workspace, testable core contracts, architecture and continuous integration |
| 1 | Native editor, central 3D viewport, camera, selection and transform editing |
| 2 | Personal connections, reviewed AI edits, Meshy OAuth, Blender, GLB rendering and atomic undo/redo |
| 3 | Shared rooms, snapshots, file changes, presence and soft locks |
| 4 | Physics, audio, visual rules, RON persistence and two-client verification |

## License

Choose either the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE). The SPDX expression is `MIT OR Apache-2.0`.
