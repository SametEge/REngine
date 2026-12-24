# Contributing to REngine

Thank you for helping. This page is enough to build REngine, run its tests and send a change. [Architecture](docs/ARCHITECTURE.md) explains how the code is put together.

## What you need

A computer with 64-bit Windows 10 or 11 and about 25 GB of free space. The normal build and the normal tests need no graphics card, no account and no Blender.

1. **Git** from [git-scm.com](https://git-scm.com/downloads/win).
2. **Rust** from [rustup.rs](https://rustup.rs). Take the standard installation. It installs the stable version for `x86_64-pc-windows-msvc`.
3. **Build Tools for Visual Studio** with the part "Desktop development with C++". REngine has no C++ code, but every Windows program needs the system libraries that come with it. The installer of Rust offers to install this part if it is missing.

Open a new terminal afterwards and check that these commands answer:

```powershell
git --version
rustc --version
```

If a build stops because your Rust is too old, run `rustup update stable`.

## Build and start

```powershell
git clone https://github.com/SametEge/REngine.git
cd REngine
cargo build --workspace --locked
cargo run --locked -p rengine_editor
```

The first build downloads all libraries. Later builds only do what has changed.

Build the whole workspace at least once. The editor starts two other programs from its own folder: `rengine_player.exe` when you export a game, and `rengine_mcp.exe` when you connect a coding agent.

Your build uses the same settings, chats and projects as an installed REngine. To keep them apart, give the terminal another folder before you start the editor:

```powershell
$env:LOCALAPPDATA = "$env:TEMP\rengine-try"
cargo run --locked -p rengine_editor
```

## The three checks

Run these in the main folder before you send a change. All of them have to end without an error.

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

[ci.yml](.github/workflows/ci.yml) tells GitHub to run the same checks for every pull request and every change of `main`: on Windows and Linux with the tests, on macOS without them. The page [Actions](https://github.com/SametEge/REngine/actions) shows the last results.

While you work, it is enough to test one package, or one file with tests:

```powershell
cargo test --locked -p rengine_ui
cargo test --locked -p rengine_core --test replay
```

`--locked` keeps the exact versions of all libraries. If you change a dependency, run one command without it and send the new `Cargo.lock` too.

## Tests that need more

The normal tests work in temporary folders and connect only to your own computer. Windows draws their pictures on the processor.

Some tests are switched off because they need something special. Run them when you change that part.

| What it needs | Command |
| --- | --- |
| A graphics card, for the 3D view | `cargo test --locked -p rengine_render --lib -- --ignored native_gpu every_card --test-threads=1` |
| A graphics card, for the editor | `cargo test --locked -p rengine_runtime --lib -- --ignored another_device` |
| A graphics card, for an exported game | `cargo test --locked -p rengine_player -- --ignored native_gpu` |
| A graphics card, for the question of the Setup | `cargo test --locked -p rengine_editor -- --ignored native_gpu graphics_card` |
| A graphics card whose driver tells its memory | `cargo test --locked -p rengine_render --features meter --lib -- --ignored the_driver_tells` |
| Blender 4.2 or newer | `cargo test --locked -p rengine_assets -p rengine_runtime --lib -- --ignored blender delayed_model --test-threads=1` |
| The built player: first run `cargo build --locked -p rengine_player` | `cargo test --locked -p rengine_runtime --lib -- --ignored becomes_a_game real_game` |
| It writes test entries into the Windows Credential Manager and removes them | `cargo test --locked -p rengine_editor --lib -- --ignored forgetting codex_sign_in` |
| It writes test entries into your part of the registry and removes them | `cargo test --locked -p rengine_setup --lib -- --ignored entries_of_a_trial` |
| An installed Codex program. It runs with an empty profile and without the internet | `cargo test --locked -p rengine_ai --lib -- --ignored the_installed_program` |

REngine finds Blender in its usual folder. If yours is somewhere else, put the full path of `blender.exe` into the variable `RENGINE_BLENDER`.

Two hints for hard cases:

- The test of random edits in a room prints a line like `ROOM_SEED=17` when it fails. Set this variable to repeat exactly that run.
- The tests of the Setup can store every page as a picture. Set `RENGINE_SETUP_PICTURES` to a folder and run `cargo test --locked -p rengine_setup --lib every_page_is_painted`.

## Linux and macOS

REngine is made for Windows. The checks on Linux and macOS only watch over the parts that do not depend on Windows. Nobody has used the editor there yet.

On Ubuntu 24.04 these packages are needed. The last two draw on the processor, for tests that make pictures:

```sh
sudo apt-get install pkg-config libasound2-dev libssl-dev libxkbcommon-dev libwayland-dev libx11-dev libvulkan1 mesa-vulkan-drivers
cargo fetch --locked
```

`cargo fetch` also gets the libraries for Windows. One test reads their list without a network.

## Build the Setup

```powershell
cargo run --release --locked -p rengine_package -- --trial
```

This builds the Setup and the portable archive into `target\installer`. `--trial` then installs, repairs, updates and removes the finished Setup in a temporary folder. Nothing is signed or uploaded.

## Texts and translations

Every text on the screen exists in English and in Turkish. The English text stands in the code. This is where the Turkish one goes:

| English text | Turkish text |
| --- | --- |
| A button or label in `rengine_ui` | Right beside it: `tr("Open project", "Proje aç")` |
| A message from another package, for example `rengine_runtime` | `crates/rengine_ui/src/locale.rs`. Add a line to `editor_status`, or to `room_status` for rooms. The English text has to be exactly the same |
| A message with a name or a number in it | The list `NAMED` in the same file, or `PAIRED` for two names |
| Results of the export | `crates/rengine_ui/src/locale/export.rs` |
| Instructions beside an exported game | `crates/rengine_export/src/notes.rs` |
| The menu of an exported game | `Words::pick` in `crates/rengine_player` |
| Errors before the window of the editor opens | `crates/rengine_editor/src/messages.rs` |
| The Setup | `Language::pick` in `installer/setup` |

Then run `cargo test --locked -p rengine_ui -p rengine_runtime`. These tests fail when a message has no Turkish text or when the font has no picture for a character.

If you do not speak Turkish, say so in the pull request. Somebody else can add the text.

The Turkish interface says "YZ" for AI. A guide in `docs/guide` has a Turkish file beside it, such as `room.md` and `room.tr.md`. Both have the same headings.

## Rules for the code

- Names, comments, documents and commit messages are in English. Issues can be in English or in Turkish.
- The workspace forbids `unsafe`. It also refuses `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!` and public items without a description. This includes tests: a test returns a `Result`.
- Errors have types, made with `thiserror`.
- Nothing may hold up a frame of the editor. Files, network and other programs belong on a thread.
- A project changes only through the operations of `rengine_core`. [Who may change a project](docs/ARCHITECTURE.md#who-may-change-a-project) shows the ways.
- Saved files stay readable. A new field gets a default value and a test that opens a file without it.
- A button does what it says. Do not add one for something that does not exist yet.
- `rengine_server` stays free of window, graphics, sound, AI and key libraries. `rengine_player` stays free of network and editor code.
- Keys, invitation links, real names and private folders never go into code, tests, pictures or reports.
- A new library needs a license that `installer/package/src/spdx.rs` accepts. If the player uses it, renew the list of its licenses with `cargo test --locked -p rengine_player --test dependencies -- --ignored` and send `crates/rengine_player/licenses.txt` too.

[Where new code goes](docs/ARCHITECTURE.md#where-new-code-goes) names the places for new tools, fields and files.

## Send a change

1. Make a fork on GitHub and a branch for your change.
2. Keep to one topic. Add a test that fails without your change.
3. Run the three checks.
4. Open a pull request. Say what changes for the person who uses REngine, and add a picture if it is visible.
5. Say what you could not try, for example another graphics card.

For a mistake that you found, [open an issue](https://github.com/SametEge/REngine/issues/new/choose). The form asks for everything that helps. Report a security problem in the way that [SECURITY.md](SECURITY.md) describes, not in a public issue.

## Licensing

Unless explicitly stated otherwise, contributions submitted for inclusion are dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at the recipient's option.
