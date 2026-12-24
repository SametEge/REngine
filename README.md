<div align="center">

<img src="docs/rengine-logo.png" width="120" alt="REngine logo, a folded-paper hummingbird">

# REngine

[Türkçe](README.tr.md)

</div>

REngine is a free program for Windows. With it you build small 3D games without writing code: you put things into a scene with the mouse, press **Play** to try your game and send it to your friends as one file. It speaks English and Turkish.

## [Download REngine for Windows](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe)

**Runs on:** 64-bit Windows 10 (version 1809 or newer) and Windows 11 with a graphics card that supports DirectX 12 or Vulkan. You do not know your graphics card? Setup looks at it and tells you if it is not enough. You do not need to install anything else, and you do not need an account.

Your browser and Windows may warn you about the file, because REngine has no paid signature yet. If you got it from this page, keep it in the browser and open it. When Windows shows “Windows protected your PC”, click “More info”, then “Run anyway”. [How to check the file first](#check-the-download)

[ZIP file without installation](https://github.com/SametEge/REngine/releases/latest/download/REngine-Portable.zip) · [SHA256SUMS](https://github.com/SametEge/REngine/releases/latest/download/SHA256SUMS) · [All versions](https://github.com/SametEge/REngine/releases)

![The editor of REngine: the list of the scene on the left, a 3D world in the middle, and the place, size and color of the chosen thing on the right](docs/images/editor.jpg)

## Your first game

**Collect and finish** is a small game that already works. You move its coins, add another one, win, bring in your own model and send the game to a friend. [The guide](docs/guide/first-game.md) shows every step and what you see after it.

| 1. Choose the template | 2. Move a coin and add a new one |
| --- | --- |
| ![The page for a new project with the chosen template, a name and three coins](docs/images/first-game-1-template.jpg) | ![The editor with a small island, yellow coins on a path and a green gate](docs/images/first-game-2-editor.jpg) |
| 3. Press **Play** and collect the coins | 4. Go through the gate and win |
| ![The game while playing, with the blue ball and the score above the scene](docs/images/first-game-3-play.jpg) | ![The end of the game with the words You won and the full score](docs/images/first-game-4-won.jpg) |

## What you can do

| You want to | What REngine gives you | Guide |
| --- | --- | --- |
| Build a world | Simple shapes, a sun, colors, groups and scenes, and **Undo** for every step | [Your first game](docs/guide/first-game.md) |
| Use your own things | Drag models (GLB, glTF), pictures (PNG, JPEG) and sounds (WAV) into the window | [Bring in your own model](docs/guide/first-game.md#8-bring-in-your-own-model) |
| Get help from an AI | Say in the chat what should change, look at the preview and decide | [AI](docs/guide/ai.md) |
| Make a new 3D model | Describe it to Meshy, or let Blender make a simple one on your computer | [Models from Meshy and Blender](docs/guide/ai.md#3d-models-from-meshy-and-blender) |
| Teach the chat something | Add a skill, a text with instructions, and call it by its name | [Skills](docs/guide/skills.md) |
| Build with friends | Work on one project at the same time | [Rooms](docs/guide/room.md) |
| Finish your game | One ZIP file for a friend, or a folder for Steam or the Epic Games Store | [Export](docs/guide/export.md) |
| Fit REngine to your computer | Choose the graphics card, the quality and how many pictures it draws per second | [System](docs/guide/system.md) |

## With or without AI

You decide how much AI you want. An AI only makes suggestions. Your project changes when you press **Apply**, and **Undo** takes it back.

| | What you need | What you do |
| --- | --- | --- |
| Without AI | No account and no internet | Build, play, save and export everything by hand |
| With an account | An account or a key from an AI service, or an AI on your own computer, for example with Ollama | Write in the chat what should change |
| With your AI program | Claude Code, Codex, Cursor or Antigravity on your computer | Talk to that program. It works in the project that is open in REngine |
| With your own skill | A text file with the name `SKILL.md`, and an account for the chat | Drag it into REngine and use it in the chat |

An AI service can charge you for its answers. REngine itself has no accounts and sells nothing. [The guide for AI](docs/guide/ai.md) says what leaves your computer and who reads it.

## Build together

Press **Room** at the top, open a room and send your friends the link. Everybody sees at once what the others change. You decide who can edit and who can only look around.

The room is on your own computer, and there is no server in between. In the same network your friends only need the link. For friends somewhere else you need a private network (VPN) or a setting in your router. [The guide for rooms](docs/guide/room.md) explains both.

## Send your game

Press **Export**. REngine looks for mistakes, plays the game once by itself and packs it into one ZIP file. Your friend extracts the file and starts the game, without REngine, without an account and without internet.

For Steam and the Epic Games Store you get a folder with instructions. You upload it yourself with your own account. [The guide for exports](docs/guide/export.md) goes through all of it.

## Check the download

Windows warns you because REngine has no signature. A signature costs money and tells Windows who made a program. The warning does not mean that Windows found a virus. You can check that your file is exactly the one from this page:

1. Open the folder with the file, click into the line with its address at the top, type `powershell` and press Enter.
2. Type `Get-FileHash .\REngine-Setup.exe` and press Enter.
3. Open [SHA256SUMS](https://github.com/SametEge/REngine/releases/latest/download/SHA256SUMS) and compare the long number beside the same file name. Capital and small letters do not matter.

If the numbers are different, delete the file without opening it and download it again. The same number means that the file arrived undamaged. It does not prove who made it, so take REngine only from this page. If Windows blocks the file completely, do not switch off a protection for it.

## Known limits

- REngine is young. It was tried on one computer with Windows 11, a GeForce RTX 5070 and the graphics inside an AMD processor. Nobody has tried it on a fresh Windows or with other graphics cards yet.
- Nobody has tried an exported game on a second computer or a room between two computers yet. Nobody has used the AI of this version with a real account, or in a real conversation in Claude Code, Codex, Cursor or Antigravity.
- The games are about walking, collecting and reaching a finish. You cannot write your own rules yet, and things do not fall or roll.
- A finished game has one scene and runs on Windows only. There is no REngine for macOS or Linux.
- REngine does not update itself. You download the new version here, and your projects stay.

[The full list](docs/guide/system.md#known-limits) says for each limit what you can do about it.

<a id="getting-started"></a>

## Build from source

This part is for developers. You need Git, Rust and the C++ build tools of Visual Studio. [CONTRIBUTING.md](CONTRIBUTING.md) shows how to install them, how to build and test REngine, and what to know about Linux.

## Architecture, contributing, license

- [How REngine is built](docs/ARCHITECTURE.md): the packages, the file formats and the borders between them.
- [How to contribute](CONTRIBUTING.md): build, test, translate and send a change.
- [How to report a security problem](SECURITY.md).

REngine is free under the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), as you like.
