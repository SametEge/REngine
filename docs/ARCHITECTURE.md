# Architecture

REngine is a native game editor for Windows, written in Rust. This page explains how the code works. It is for people who want to change it.

- To build and test the code, read [CONTRIBUTING.md](../CONTRIBUTING.md).
- To use the editor, start with [Your first game](guide/first-game.md).
- For system requirements, limits and licenses, see [System](guide/system.md).

## Programs

| Program | Package | What it does |
| --- | --- | --- |
| `rengine_editor.exe` | `rengine_editor` | The editor and its window |
| `rengine_player.exe` | `rengine_player` | Runs an exported game. Every exported game contains a copy of it |
| `rengine_mcp.exe` | `rengine_mcp` | A coding agent starts it. It passes tool calls on to the open editor |
| `rengine_server.exe` | `rengine_server` | Keeps a shared room open without an editor, for example on a computer that is always on |
| `REngine-Setup.exe` | `rengine_setup` | Installs, updates, repairs and removes REngine for one Windows user |
| `rengine_package.exe` | `rengine_package` | Builds the Setup, the portable archive and their checksums |

The Setup and the portable archive contain the first four. The editor looks for the player and the agent program in its own folder, so these three always lie side by side.

## Packages

The workspace has 20 packages. In the picture an arrow points to the package that is used. An arrow is left out when a longer way already shows it. The table names all of them.

```mermaid
flowchart TD
  rengine_editor --> rengine_runtime
  rengine_runtime --> rengine_ui
  rengine_runtime --> rengine_server
  rengine_runtime --> rengine_render
  rengine_runtime --> rengine_canvas
  rengine_runtime --> rengine_physics
  rengine_ui --> rengine_ai
  rengine_ui --> rengine_skills
  rengine_ui --> rengine_mcp
  rengine_ui --> rengine_collab
  rengine_ui --> rengine_export
  rengine_server --> rengine_collab
  rengine_export --> rengine_game
  rengine_player --> rengine_game
  rengine_player --> rengine_render
  rengine_game --> rengine_ecs
  rengine_game --> rengine_audio
  rengine_game --> rengine_core
  rengine_audio --> rengine_assets
  rengine_render --> rengine_assets
  rengine_render --> rengine_core
  rengine_ai --> rengine_core
  rengine_mcp --> rengine_core
  rengine_collab --> rengine_core
  rengine_physics --> rengine_core
  rengine_setup --> rengine_canvas
  rengine_package --> rengine_setup
```

| Package | What it holds | Uses |
| --- | --- | --- |
| `rengine_core` | The project as plain data and the only operations that change it | none |
| `rengine_assets` | GLB models with skeletons, and the work with a local Blender | none |
| `rengine_ecs` | The fixed clock and the schedule of a running game, on `bevy_ecs` | none |
| `rengine_skills` | Checks and stores instructions for the chat | none |
| `rengine_canvas` | Paints panels with the processor, for a window without a graphics device | none |
| `rengine_audio` | Plays sounds with Kira | `rengine_assets` |
| `rengine_physics` | Empty storage for Rapier bodies. Nothing is simulated with it yet | `rengine_core` |
| `rengine_ai` | Accounts, AI providers, tool calls of the assistant, Meshy | `rengine_core` |
| `rengine_collab` | The guest's side of a room: edits, conflicts, encrypted connection | `rengine_core` |
| `rengine_server` | The room itself: order of edits, permissions, files | `rengine_collab`, `rengine_core` |
| `rengine_mcp` | The tools for coding agents, their link to the editor and their settings files | `rengine_core` |
| `rengine_render` | Opens graphics devices, draws scenes with wgpu, measures frames | `rengine_assets`, `rengine_core` |
| `rengine_game` | Rules, camera, media and file format of a running game | `rengine_assets`, `rengine_audio`, `rengine_core`, `rengine_ecs` |
| `rengine_export` | Checks a project and turns it into a finished game | `rengine_core`, `rengine_game` |
| `rengine_player` | The program inside an exported game | `rengine_core`, `rengine_game`, `rengine_render` |
| `rengine_ui` | All panels and texts of the editor in English and Turkish | `rengine_ai`, `rengine_assets`, `rengine_collab`, `rengine_core`, `rengine_export`, `rengine_mcp`, `rengine_skills` |
| `rengine_runtime` | The running editor: window, frame, session, files, threads | every package above except `rengine_player` |
| `rengine_editor` | The start: arguments, one editor per user, answers for the Setup, error messages | `rengine_render`, `rengine_runtime` |
| `rengine_setup` | The Setup program | `rengine_canvas` |
| `rengine_package` | The command that builds the packages for people | `rengine_setup` |

Some directions are rules:

- `rengine_core` knows no window, file, network or AI.
- `rengine_ui` never uses `rengine_runtime`. It gets something to show and hands back what the person wants. It changes nothing by itself.
- `rengine_player` contains no account, network or editor code. The test `the_player_has_no_account_network_or_editor_code` reads its dependencies and fails otherwise.
- `rengine_server` needs no window, graphics card, sound or AI library.
- Only `rengine_ai` has a web client.

## The project

A project is one value: `ProjectSnapshot` in `rengine_core`. It holds the sun light, the objects, up to 32 resources, up to 32 scenes and a revision number.

- An object has an ID, a name, a shape, a transform, a color, an optional role in the game (player, collectible or finish) and components. The components are parent, hidden, locked, empty, camera, light, collider, walkable, HUD, texture and sound.
- A shape is a cube, sphere, cylinder, cone, plane or a mesh.
- A resource is an imported model, picture or sound. The project holds its name, size and SHA-256 digest. The file itself lies in the folder of the project.
- An ID is a random UUID (version 4) and never changes. Names can change.
- The axes are right-handed: +Y is up and -Z is forward. One unit is one meter. Positions reach 100,000 m in each direction, and a scale lies between 0.001 and 1000. Rotations are unit quaternions in XYZW order.

### One way to change it

`SceneOp` is the closed list of operations: add, replace, move, color or delete an object, set the light, set the points of a collectible, change a resource, and work with scenes.

- `ProjectSnapshot::edit` takes a list of operations. It applies all of them or none, checks every value and returns the operations that take the edit back. Every edit raises the revision by one.
- `OpBatch` is such a list with an ID and the revision it was made for. It holds 1 to 64 operations. `apply_recorded` refuses it when the project has changed since then.

[op-batch.json](examples/op-batch.json) is a batch that adds a gate and then moves it. `cargo test -p rengine_core --test replay` plays it, refuses an old revision and takes it back.

## Who may change a project

| Who | How a change arrives | What has to agree |
| --- | --- | --- |
| The person | Every button, key and drag becomes an `Action`. `EditorSession::action` passes it on to the history | The object is not locked, no preview is shown and the game is not running |
| The built-in AI | Its answer holds tool calls. They become one preview | The JSON Schema, the tools that were offered, a trial on a copy, the revision and the person's **Apply** |
| A coding agent | It calls a tool of `rengine_mcp`. The change becomes a preview too | The main switch, the permission for this program in this project, the revision and the person's **Apply** |
| Other people in a room | The room puts the edits of everybody into one order and sends them to everybody | The role of the sender, the fields that the edit touches, and the digest of the result |

All of them end in the same checks of `rengine_core`. Three more rules hold for everybody:

- There is one preview at a time, for the assistant and all agents together. It is shown in the 3D view and changes nothing. An agent can ask for a decision, but it cannot press **Apply**.
- A running game never changes the project. It works on a copy that is thrown away.
- An export reads the saved files and never writes into the project.

Each applied change is one step of the history. The history keeps 128 steps. In a room everybody has a history of their own edits.

## The way of a frame

`rengine_runtime/src/application.rs` owns the window. It runs on the main thread, and winit calls it for every event. `frame.rs` draws one frame:

1. **Get a picture buffer** from the graphics device. If the device was lost, the editor looks for another one.
2. **Collect results.** The editor asks every worker once whether something has arrived: room, import, files, assistant, export, skills and coding agents. It never waits for them.
3. **Draw the panels.** `rengine_ui` gets a `PanelModel` and fills lists with the wishes of the person.
4. **Carry out the wishes** in a fixed order. Now the project may change.
5. **Move the game.** While Play runs, the game takes fixed steps of 1/60 second. At most 250 ms are made up for after a long frame.
6. **Tell the room** about new edits and about what the person is moving.
7. **Draw the scene** into a texture, and then the panels with this texture into the window.

Dragging an object only changes what is shown. The edit is made once, when the mouse button is released.

The editor sleeps while nothing happens. It draws with the chosen frame limit while the person works, a game runs, files arrive or a room is lively. While only a job in the background runs, it draws every 100 ms. A minimized editor stays in its room and looks after it ten times a second.

## Graphics devices

`rengine_render` opens a device and draws. `rengine_runtime/src/graphics.rs` chooses the device and reacts to errors.

- On Windows the editor tries Vulkan first, then Direct3D 12, then OpenGL for old cards. Without a card, Windows draws on the processor, which is slow. The code also has branches for Linux (Vulkan) and macOS (Metal). Nobody has run the editor there.
- Drivers are loaded and devices are opened on worker threads. A new device has to draw a correct test picture before the editor uses it.
- Until the first device is ready, the processor paints the panels, so the window can be used and closed at once.
- A card that is busy with another program is waited for. The editor names the reason and does not give up the driver.
- Before a driver loads, the editor writes the name of the interface into `graphics-start.json`. It removes the note after three pictures. An interface that crashed or hung is skipped at the next start, until the person chooses it again.
- After another card was chosen, the person has 15 seconds to confirm it. Otherwise the old one comes back.
- If no device can draw the scene, the panels stay open so that the work can be saved.
- An exported game and the check of the Setup try the same interfaces in the same order. On the processor, a game draws with half the resolution and without shadows.

The scene goes into its own texture. This allows a smaller resolution than the window, with a simple filter or AMD FSR 1 to enlarge it. Shadows, edge smoothing, resolution and the frame limit are settings. There is no ray tracing and no DLSS.

This command measures a saved scene without the panels:

```sh
cargo run --release --locked -p rengine_render --example measure -- --scene MyGame/scene.json --backend vulkan
```

## Play, games and export

`rengine_game` holds everything that a running game needs: rules, camera, media and the format of the game files. **Play** in the editor and the exported game run this same code.

- A `Game` copies one scene into a world of its own. The rules are those of the "collect and finish" game: walk, run, jump, collect coins and reach the finish.
- The player stands on walkable objects and stops at colliders. This is simple code of its own. There are no rigid bodies, joints or forces.
- Media are checked by their content, not by their name. REngine reads GLB, glTF with embedded data, PNG, JPEG and PCM WAV. A file with a reference to another file is refused. One file may have 64 MiB, all files of a project together 256 MiB.

`rengine_export` makes a game in five steps: check the project, write the files, test the finished game, pack it and read the result back. It works without a network and uploads nothing.

- It checks the saved project, not the unsaved one.
- The test starts the finished program in its new folder with `--check`. A scripted player also tries whether the finish can be reached.
- It looks for things that look like keys and for private folders in the files.
- It never overwrites an existing game. After a stop or an error nothing is left behind.
- While a game is being written, the editor opens no other project and enters no room.

The exported game reads `data/game.json` and the files beside it. Each file has a SHA-256 digest there. `rengine_player` writes no file and opens no network connection.

## The built-in AI

`rengine_ai` talks to the provider that the person connected: OpenAI, Anthropic, Gemini, OpenRouter, Ollama, another server with an OpenAI-compatible interface, or ChatGPT through the installed Codex program. Codex gets an empty folder and a profile of its own. Its shell and its web search are switched off.

A message goes this way:

1. The editor builds the request: the message, the last entries of this conversation, the chosen skill and what is attached. The scene and the selection are attached at first, and the person can take them off. The scene goes along as text. The files of models, pictures and sounds are never sent.
2. The answer is text, tool calls or both. An answer may have up to 256 KiB.
3. `provider/tools.rs` accepts only tools that this request has offered. It checks the calls against the schema and tries the whole list on a copy of the project.
4. The result becomes a preview. **Apply** makes one edit out of it.

| Tool | What it proposes |
| --- | --- |
| `spawn_entity` | A new cube, sphere, cylinder, cone or plane |
| `update_transform` | Another position, rotation and scale |
| `set_material` | Another color |
| `set_lighting` | Another sun |
| `delete_entity` | An object to delete |
| `meshy_generate` | A model from Meshy. It costs credits, so the person confirms it first |
| `blender_model` | A model from the local Blender, or a smaller copy of a selected one |

The contracts are [scene-tools.schema.json](scene-tools.schema.json) and [asset-tools.schema.json](asset-tools.schema.json). The program itself reads these two files. The scene schema also describes `attach_physics`, `add_trigger_rule` and `edit_project_file`. These three are reserved: the editor does not offer them and refuses a proposal that contains one. The [example](examples/scene-tools.json) shows every call of the schema, so the editor would refuse it as a whole.

**Meshy** runs on its own servers. Signing in happens in the browser. Creating, texturing and downloading a model are separate steps with separate confirmations.

**Blender** runs as a second process with an empty profile in a temporary folder. It gets a script that is built into REngine, numbers and a cleaned copy of the model. The answer of the AI never becomes a script. A job ends after 120 seconds at the latest. Blender still has the rights of the Windows user: this is no sandbox.

**Skills** are instructions for the chat in the format of [agentskills.io](https://agentskills.io/specification). `rengine_skills` reads a `SKILL.md`, a folder or a ZIP file, shows what is in it and stores the approved version for one project. REngine never runs a program from a skill. A skill travels to the provider as data inside the message. It can only reduce the tools that a request offers.

## Coding agents

Claude Code, Codex, Cursor and Antigravity can work with the open editor through the Model Context Protocol.

```mermaid
flowchart LR
  agent[Coding agent] -- standard input and output --> server[rengine_mcp.exe]
  server -- named pipe --> editor[Open editor]
  editor -- preview --> person[Person]
```

- The agent starts `rengine_mcp.exe`. This program finds the open editor through a file in the profile that holds the name of the pipe and a random key. Both sides prove that they know the key. The key itself is never sent.
- The pipe is open for the Windows account of the person only. Other computers are refused.
- There are 13 tools: `editor_status`, `open_project`, `read_scene`, `import_file`, `preview_changes`, `apply_preview`, `discard_preview`, `undo_change`, `start_play`, `stop_play`, `read_play`, `test_play` and `check_export`. None of them runs a command, reads a free path, opens a network connection or returns a key. Only `open_project` can start a program, and this is always the editor. `check_export` runs the check of the export window.
- The main switch is off at first. After that every program needs its own permission in every project. It can be limited to reading, or allow changes, Play and the export check.
- `import_file` only takes files from the folder `incoming` of the project.
- One preview holds up to 64 changes. A click on **Apply** counts after the preview was visible for 0.7 seconds, so that nobody confirms something by accident.
- In a room the change counts as an edit of the person who pressed **Apply**, and it follows the rules of the room. It has to wait while somebody else moves one of the objects. The agent of a viewer can propose nothing, and `undo_change` is refused, because everybody there has a history of their own.
- Connecting a program writes only into the folder of the project and keeps every other entry of a settings file. An entry for REngine that brings its own variables, folder or address counts as damaged, and the repair removes them. The old version of a file is copied into the profile first.

## Rooms

A room lets several people edit one project. `rengine_server` is the room, `rengine_collab` is the side of a guest. The editor of the owner runs the room itself, or `rengine_server.exe` does it without a window.

- The room decides the order of all edits. Every copy applies them with the same code. After each edit the room sends a SHA-256 digest of the project. A copy with another digest is fetched again.
- An edit names each field that it changes, with its old and its new value. Two people can change different fields of one object at the same time. If both change the same field, the later one sees a conflict and decides.
- A guest who loses the connection keeps working on a local copy. Up to 512 edits wait and are merged later.
- Files are sent in small pieces between the edits. They are stored under their SHA-256 digest.
- The roles are owner, editor and viewer. The room checks them for every message.
- A guest does not trust the room either. `gate.rs` ends the connection when a message fits no real room, for example because it names too many files or people. After 8 ms a frame takes no more news from a room, and the rest waits for the next frame.
- Positions of people, their selection and what they are moving are sent up to 20 times a second. They are never stored. [presence.json](examples/presence.json) shows such a picture.

The connection is TCP with the Noise pattern `Noise_NKpsk0_25519_ChaChaPoly_SHA256`. The invitation link holds the identity of the room and a secret, so it is as private as a key. The usual port is 47800. The owner chooses whether only programs on the same computer can connect or also other computers. REngine opens no port in a firewall or router, and there is no server of REngine in between.

The guide has [the limits of a room](guide/room.md#limits). They are constants in `rengine_collab/src/message.rs` and `rengine_server/src/limits.rs`. After 24 failed attempts an address has to wait 60 seconds.

The tests of rooms use simulated guests and two editors inside one test, all on one computer. Nobody has tried a room between two real computers yet.

## Start, Setup and packages

- `rengine_editor [PROJECT]` opens the editor. One user has one editor at a time: a second start brings the open window to the front and hands over its project. The other arguments are for the Setup and for scripts. They are listed at the top of `crates/rengine_editor/src/lib.rs`.
- The Setup works for one Windows user and never asks for administrator rights. Installing, updating and repairing are the same work: the new files are prepared beside the old ones and exchanged at the end. If something fails, the old version comes back. Projects stay when REngine is removed.
- `rengine_package` builds the four programs, collects their licenses, looks for keys and private paths in the files, and writes `REngine-Setup.exe`, `REngine-Portable.zip` and `SHA256SUMS` into `target/installer`. The names are the same in every version, so that a link to the newest one keeps working. Nothing is signed or uploaded.

## Threads

The main thread owns the window, the project and the running game. Everything slow happens elsewhere and sends its result back through a channel. A frame only looks whether something has arrived.

| Thread | Work |
| --- | --- |
| Main thread | Window, input, panels, project, Play, drawing commands |
| `rengine-local` | Two Tokio workers and up to three helpers for the assistant, Meshy, Blender and the Windows Credential Manager |
| Graphics workers | Loading drivers, opening devices, `Shaders`, `rengine-graphics-memory`, `rengine-graphics-files` |
| `rengine-skills` | Reading, checking and storing skills |
| Import and export | One thread each for reading files and for making a game |
| `rengine-bridge` | Waits for coding agents. Each connected program has a thread `rengine-bridge-guest` |
| `room client`, `room host` | Connection of a guest, and the room itself. Another thread opens, stores and closes rooms |
| `rengine-later-starts` | Waits for a second start of the editor |

One exception is left: opening and saving a project runs on the main thread. A large project can hold up the window for a moment.

## Saved files

Projects, settings and conversations are first written completely under a temporary name and then exchanged, so that a crash leaves the old or the new version. New fields need a default value, because older files do not have them.

### The project folder

| File | Content |
| --- | --- |
| `scene.json` | The project, up to 16 MiB |
| `assets/<id>.glb` | A model from Meshy or Blender |
| `assets/<id>.source` | An imported file, unchanged |
| `.edit.lock` | Held while an editor has the project open |
| `incoming/` | Files that a coding agent offers for import |
| `.mcp.json`, `.codex/`, `.cursor/`, `.agents/`, `.claude/` | Only after a coding agent was set up here |

Saving is refused if `scene.json` was changed by another program in the meantime. Missing or damaged files do not stop a project from opening.

### The profile

The profile is the folder `REngine` in the local application data of the Windows user (`%LOCALAPPDATA%\REngine`). The Setup can delete everything in this table after a separate question.

| Name | Content |
| --- | --- |
| `settings` | Language, choices for each project, export choices, graphics card and quality |
| `accounts` | Names, providers and models of the accounts, and a private folder for each ChatGPT sign-in. No keys |
| `chat` | The conversations of each project |
| `skills` | Installed skills of each project |
| `characters` | Characters from Meshy that are not finished yet |
| `bridge` | Permissions of coding agents, the address of the open editor, copies of changed settings files |
| `rooms` | Known rooms, the links to them, own rooms and copies for work without a connection |
| `running` | Marks the open editor |
| `recent.json`, `recent.lock` | The list of recent projects |

API keys and sign-ins are kept in the Windows Credential Manager, never in a file of REngine. New projects go into the folder `Projeler` beside these, unless the person chooses another place.

### The folder of a room

`room.json` holds the last complete state, `journal.jsonl` every edit since then, `people.json` the members and invitations, and `files/` the shared files. An edit is on the disk before anyone hears that it was accepted. After a power failure at most the last half second can be missing.

## Limits of trust

REngine treats these as possibly hostile: answers of an AI, calls of a coding agent, messages from a room, skills, imported files and projects from other people. All of them have size limits, are checked completely and never run as a program. Characters that nobody can see are taken out of names before an AI reads them, because they could hide a message.

What leaves the computer:

| When | What | Who gets it |
| --- | --- | --- |
| A chat message is sent | The message, the last entries of the conversation, the chosen skill and the attachments | The provider that the person connected |
| A Meshy step is confirmed | The description of the model | Meshy |
| The optional AI review of an export is sent | The text that was shown before | The connected account |
| A room is open | The project, its files, display names, selections and previews | The people in the room |
| A coding agent reads the project | The scene, the state of the game or the export check | That program and the service behind it |

There is no telemetry, no search for updates and no server of REngine.

Never sent to a room: conversations, prompts, accounts, credits, keys and folders of the computer. The messages of a room have no field for them.

[SECURITY.md](../SECURITY.md#what-rengine-cannot-protect) lists what REngine does not protect against, and explains how to report a problem.

## Where new code goes

| You want to add | Change these places | What reminds you |
| --- | --- | --- |
| An operation on the project | `SceneOp` in `rengine_core`, `change.rs` in `rengine_collab` | Raise `PROTOCOL_VERSION` when something that is sent changes |
| A field of an object | `Components` in `rengine_core` with a default value, `field` in `rengine_ui/src/room/overlay.rs` | `every_field_that_can_collide_has_a_name` |
| A tool of the assistant | `scene-tools.schema.json` and its example, `provider/tools.rs` in `rengine_ai`, `tools.rs` in `rengine_skills` | `documented_example_covers_every_declared_tool`, `the_store_and_the_chat_know_the_same_tools` |
| A tool for coding agents | `tools.rs` in `rengine_mcp`, `bridge` in `rengine_runtime` | The tests of `rengine_mcp` |
| A file in the profile | `PERSONAL` in `rengine_runtime/src/startup.rs` | The Setup deletes only the names in this list |
| A program for people | `PROGRAMS` in `installer/package/src/programs.rs` | Only this list decides what the Setup and the archive contain |
| A library in the player | `crates/rengine_player/licenses.txt` | `the_notices_name_every_library` |
| A text on the screen | See [CONTRIBUTING.md](../CONTRIBUTING.md#texts-and-translations) | `every_message_of_the_editor_runtime_has_a_turkish_text` and others |
