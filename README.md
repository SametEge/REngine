# REngine

[![CI](https://github.com/SametEge/REngine/actions/workflows/ci.yml/badge.svg)](https://github.com/SametEge/REngine/actions/workflows/ci.yml)

REngine is an open-source Rust engine for building games together in one shared 3D project. The design puts a live viewport at the center of a native editor. Artists and designers will be able to make direct edits or propose changes with a personal AI account. Both paths use the same reviewable scene operations.

**Phase 0 · Foundations.** You can replay scene edits, run a fixed-step ECS simulation, test asset lifetimes and validate scene tool examples offline. The editor and server binaries report build information and exit. No window, network listener, credential access or AI calls run at this stage.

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

The tests require no GPU device, audio device, remote service or API key. To inspect the two binary targets, run the following commands.

```sh
cargo run --locked -p rengine_editor
cargo run --locked -p rengine_server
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
