# REngine

[![CI](https://github.com/SametEge/REngine/actions/workflows/ci.yml/badge.svg)](https://github.com/SametEge/REngine/actions/workflows/ci.yml)

REngine is an open-source Rust engine for building games together in one shared 3D project. Its native editor puts a live 3D viewport at the center of the workspace. Manual edits and future AI proposals share the same scene operation model.

**Phase 1 · Local 3D editor.** Open Pine Ridge, a campsite built from 83 editable primitives. Move, rotate, resize and recolor objects, then switch to Play to test the scene in an isolated simulation. The editor keeps projects and drafts in memory. Closing the window discards changes.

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

**Room** reports the local session and **AI Account** describes provider availability. The assistant saves private drafts for the current session. Provider requests, account storage and multiplayer remain future phases. The server binary reports its protocol version without opening a listener.

Default workspace tests run without a display, GPU, audio device or credentials. To verify rendering on real hardware, run the opt-in GPU readback test.

```sh
cargo test --locked -p rengine_render native_gpu_viewport -- --ignored --nocapture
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
| 2 | Local provider credentials, validated scene proposals and undo/redo |
| 3 | Shared rooms, snapshots, file changes, presence and soft locks |
| 4 | Physics, audio, visual rules, RON persistence and two-client verification |

## License

Choose either the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE). The SPDX expression is `MIT OR Apache-2.0`.
