# <img alt="" src="crates/rengine_ui/assets/kanat.png" width="32" height="32"> REngine

[![CI](https://github.com/SametEge/REngine/actions/workflows/ci.yml/badge.svg)](https://github.com/SametEge/REngine/actions/workflows/ci.yml)

REngine is an open-source Rust engine for building games in a native 3D editor. Manual edits and reviewed AI proposals share the same scene operations and undo history.

**First game, offline.** Choose **Parkurla başla** to preselect **Topla ve bitir**. Set a name, coin count and folder, then choose **Proje oluştur**. Press **Play** (**Oynat**) and move with WASD, arrow keys or a click on the track. Collect the gold and reach the green gate. **Esc** restores the editable scene. Save with **Ctrl+S** and reopen it from **Projelerim**. To add another coin, use **Toplanabilir ekle** and **Kural ekle**.

**Getting back to the guide.** Select **Başlangıç** in the project center for the first-game walkthrough and optional AI and Meshy connections. Choose **Yeni proje** to browse all templates or **Proje aç** to open an existing project.

**Local projects.** Keep `scene.json` together with its `assets` folder when moving a project. Use **Konumu değiştir** to locate a moved project. **Listeden kaldır** forgets only its shortcut. **Boş proje** starts with an empty scene. **Pine Ridge** contains 83 editable primitives.

**Optional AI tools and model import.** Ask a connected model to change the lighting, generate an asset with Meshy or build a mesh in a private Blender workspace. Review the result in the viewport before applying it. Saving writes the committed scene, rules and imported assets. Undo history and unsent drafts live in memory. Character jobs and downloaded player models are cached locally across restarts. Saved connections use your operating system's credential store.

![Pine Ridge in REngine with the Kanat theme, scene tree, 3D viewport, chat and transform inspector](docs/branding/kanat-editor.jpg)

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
| Navigate | Right-drag to orbit, middle-drag to pan, wheel to zoom. Hover the scene and use WASD to move, Q/E for height and Shift for speed. |
| Fly / Uçuş | Click **Fly** in the viewport to hide and capture the pointer. Turn with the mouse, move with WASD, rise with Space and descend with Shift. Esc or a left click releases the pointer. During Play the first Esc exits Fly and the second stops Play. |
| Select and frame | Click an object, its symbol or its hierarchy item. Ctrl+click adds more objects. Ctrl+G groups them and Ctrl+Shift+G dissolves the group. Double-click to frame it, or press F over the viewport. The curved arrow resets the camera. |
| Move, rotate, scale | Choose a tool in the viewport bar. Drag the object, or drag an arrow, ring or box. The last button turns snapping on or off (0.25 m, 15°). Escape cancels the drag. |
| Edit | In Inspector, drag a numeric field or click to type a position, rotation in degrees or scale. Use the color picker or palette to change the material. |
| Add or remove | Use **+** in Scene or right-click the viewport. Use **Delete object** or press Delete over the viewport. |
| Import | Drop up to 32 supported files on **Project Files** for the catalog. Drop one file on the viewport to place it or on chat for a removable local attachment. The attachment stays on this device. |
| Scenes | The menu below the scene heading opens or creates scenes, copies the current one and sets the startup scene. Ctrl+S saves all scenes. |
| Inspect | Open **scene.json** for a read-only view of the committed project. The grid button toggles the ground reference. |
| Play | Select an object and press **Play**. Arrow keys move its test copy. **Stop** or Escape restores the authored scene and camera. |
| History | Choose **Undo** or **Redo**, or press Ctrl+Z and Ctrl+Shift+Z. Each approved proposal is one edit. |

## Settings

Open the gear at the top right or press **Ctrl+,**. Choose **Save settings** to apply changes. **Reset defaults** lets you reset either scope before saving. **Cancel** leaves the saved preferences intact.

- **General** controls English or Turkish labels, Kanat contrast and undo/redo shortcuts. These preferences and compact chat spacing apply on this device.
- **Chat** sets the project provider, model ID and thinking level. The selectors beside the prompt override those defaults for one conversation. Choose **Use project default** to follow project changes again. Existing messages stay in the local conversation. Changes take effect on the next message after the current job finishes.
- **Context** sets automatic compaction, its threshold and an optional reply budget. Custom budgets range from 256 to 8,192 tokens, up to half of the model window.
- **Skills & tools** controls AI tool suggestions, Meshy and Blender. Scene edits, credit use and downloads still need review. You can revoke a provider’s project sharing permission immediately here.
- **Project** controls the startup grid, scene attachment and selection tracking for the current project.
- **Accounts** shows connection status and opens the account forms. Saving preferences does not log you in. Credentials stay in the OS credential store.

The editor stores personal settings in `settings/user.json` and project defaults in `settings/projects/<project>.json` under its local app data directory. Conversation overrides stay with their transcripts. The editor asks before sending project information to a provider for the first time in each session. Approval sends the pending message and can incur usage charges. Cancel restores the draft. Another provider’s messages and summaries stay local.

**Auto** leaves the reasoning parameter unset. Other levels appear only for verified model and endpoint combinations. Higher effort can take longer and use more quota. The [OpenAI Chat Completions restrictions](https://developers.openai.com/api/docs/guides/migrate-to-responses) limit some models to Auto with tools. The editor marks text-only models in the picker. See the [provider mappings](docs/ARCHITECTURE.md#project-chat).

## Connect AI and 3D tools

### Usage and accounts

Open **Accounts · Usage** in chat, **Usage & accounts** in the model menu, or **AI Account**. **+ Profile** adds a separate credential. Choose **Test & refresh** for a read-only check, **Select** to verify and switch, **Edit** to rename or remove the profile, and the arrows to order candidates. Mark **Backup** on the desired direct provider profiles, then opt in to automatic fallback.

A confirmed spend rejection can select a verified backup from a different direct provider. Review the message and approve any new transfer before sending. A rate limit, invalid credential, unknown failure or oversized prompt cannot trigger account rotation. While waiting you can cancel the wait, review a continuation or opt in to a single send after a reported reset. The app rechecks availability when the conversation is active. An unknown reset never starts a timer. The editor refuses to resume if the scene or original message changed.

Remaining credit, rate windows, per-request tokens and estimated context have different units. The panel displays provider reports and the time of observation. Missing values remain unknown. See [account data and recovery](docs/ARCHITECTURE.md#account-data-and-recovery).

Open **AI Account** and choose how to connect. A profile name is optional.

- **Sign in with ChatGPT** opens the official [Codex CLI](https://developers.openai.com/codex/auth/) browser flow. Install Codex CLI first. Each REngine profile has an independent sign-in. Select the profile again after restarting. Removing it signs out that isolated session.
- **Sign in with OpenRouter** authorizes an API key through [OpenRouter PKCE](https://openrouter.ai/docs/guides/overview/auth/oauth). Check the selected model before sending. Removing a saved key deletes the local copy. Manage or revoke the remote key in OpenRouter.
- **Claude · API key** accepts a Claude Console API key. [Anthropic requires prior approval](https://code.claude.com/docs/en/legal-and-compliance) for Claude.ai subscription sign-in in third-party products.
- **+ Profile** also supports API keys for OpenAI, Gemini, OpenRouter and configured servers. Loopback Ollama and compatible endpoints can omit a key. Choose **Load models**, select a model or enter its exact ID, then **Test & save**. On Linux, unlock a Secret Service keyring first.

The chat picker, **Settings → Chat** and each profile’s **Models** panel use account-specific lists. The active list refreshes after 30 minutes when idle. If a refresh fails, the previous list stays available for this session. Use **Refresh** to try again. Model discovery does not send a chat prompt. Listing a model does not verify chat, reasoning or tool support.

Drag the top of **Chat** to resize it or click its title to fold it. Use the model menu to select a provider and model for this conversation. Connect a saved account or enter credentials in the account form to verify access before sending.

- Ask “Which object is selected?” and follow up with “Move it one meter to the left.” **Enter** sends and **Shift+Enter** inserts a line break. Usage charges may apply. **Stop** interrupts the reply. Use **Edit** to revise a prompt, **Retry** to resend with current context or **Drafts** to save unfinished text in this window.
- Open **+** to include the scene, follow the selection or pin up to eight objects and imported assets. The provider receives metadata, including up to 128 object descriptions, and the current conversation context from its provider slot. Start a new chat in **History** for a fresh conversation.
- Expand a tool card to inspect a step. Check the viewport and change details before **Apply** or **Discard**. **Undo** reverses an applied edit. Stopping or undoing an edit cannot refund external charges.
- **History** stores transcripts as local plain-text JSON under the REngine app data directory in `chat/<project>.json`. Compaction keeps the full local transcript. If the archive exceeds 64 MiB or a save fails, the editor shows a warning and leaves the last saved file intact. Avoid putting secrets in chat. Reopening a conversation does not restore unsaved scene edits.

### Context and local compaction

Click **Context** beside the model to inspect the next request, including your draft and attached scene. The numbers estimate tokens separately from account quota. Cyan shows input, violet reserves the response, and the remaining space is available for input. Before connection, **Preview** uses the selected conversation or project model. Set the window to match your server if the panel shows an assumed size.

- **Auto-compact** defaults to 80% of the model window and runs before sending a message. Use `/autocompact off`, `/autocompact on` or `/autocompact 65%`. The alias `/autocombact` also works. Without arguments either spelling toggles the current mode.
- Choose **Şimdi sıkıştır** or type `/compact` to summarize older turns locally. Open **View summary** to check the result. The editor preserves the latest four entries verbatim. Older assistant replies use excerpts, so check important details in History.
- If a smaller safe context cannot be built, the editor stops before sending. Shorten the draft, detach unnecessary scene data, or start a new conversation. Compaction cannot spend credits or approve a job.

### Asset tools

**Meshy** — Open **AI Account → Meshy → Connect Meshy**. Approve REngine in your browser. The editor checks the balance through [Meshy's hosted MCP server](https://docs.meshy.ai/en/api/remote-mcp). Use **My models** for existing assets or **New model** to describe a mesh. Generation and optional texturing each require approval to spend credits. **Download GLB** can use your plan allowance. Stopping local tracking leaves accepted remote jobs running. Resume in **Setup**. Disconnect in the editor or revoke access under Meshy's Authorized Apps.

**Blender** — Use **AI Account → Blender → Check installation** with Blender 4.2 or newer and its [glTF exporter](https://docs.blender.org/manual/en/latest/addons/scene_gltf2.html). For a nonstandard install, set `RENGINE_BLENDER` to the absolute path of the Blender executable before launch. Under **Skills → Blender**, choose **barrel**, set height and the fraction of triangles to retain, then choose **Preview**. Use **selected** to process a copy of an imported model. The editor starts a separate background workspace. Your open Blender document stays untouched.

Both asset tools are available independently and through requests to a connected scene model. The model can propose a job. Only the editor can run a reviewed operation. Import supports self-contained GLB triangles with embedded PNG or JPEG base-color textures. Playable characters have a dedicated skinning path. [Integration details and limits](docs/ARCHITECTURE.md#asset-jobs-and-account-consent) cover credentials, cancellation and history.

### Make a playable character

With a tool-capable model and Meshy connected, type **“Oynayabileceğim bir karakter yap”** or **“Make a playable trail robot”** in **Chat**. The model proposes a humanoid. Confirm each Meshy operation separately. The editor tracks geometry, texturing and rigging, then asks before downloading the GLB.

- In **AI Account → Meshy → Saved characters**, choose **Resume** to continue the current step. If Meshy cannot rig the character, **Local rig** uses the textured model and fits a simple biped skeleton for an upright, symmetric A-pose.
- Check the textured character in the preview. **Apply** creates one undoable player. **Discard** keeps the cached file available. Save the project to reopen the placed character. The cache also allows staging the character again in a different scene.
- **Play** uses camera-relative WASD or arrow keys. Hold **Shift** to run and press **Space** to jump. Right-drag to orbit. **Stop** restores the authored scene and camera. When several players exist, select the one to control before Play.

Character jobs store the approved description, task IDs and downloaded GLB under the local application data directory in `REngine/characters`. See [character skills and limits](docs/ARCHITECTURE.md#playable-character-workflow) for supported rigs and offline tests.

![Preview of a 1.2-meter barrel generated locally in Blender, with Apply and Discard controls](docs/blender-preview.jpg)

**Room** reports the local session. The server binary reports its protocol version without opening a listener. Shared projects are planned for Phase 3.

Default workspace tests use local HTTP fixtures and a test vault. They require no paid account, GPU or Blender installation. Run the optional hardware and Blender checks separately.

```sh
cargo test --locked -p rengine_render native_gpu -- --ignored --nocapture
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
