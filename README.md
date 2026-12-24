<div align="center">

<img src="docs/rengine-logo.png" width="120" alt="REngine logo, a folded-paper hummingbird">

# REngine

[Türkçe](README.tr.md)

</div>

REngine is a free program for Windows. With it you build small 3D games without writing code: you put things into a scene with the mouse, press **Play** to try your game and send it to your friends as one file. It speaks English and Turkish.

Building, playing and exporting need no account and no internet. If you like, an AI can suggest changes, and friends can build in the same world with you at the same time.

![The editor of REngine: the list of the scene on the left, a 3D world in the middle, and the place, size and color of the chosen thing on the right](docs/images/editor.jpg)

All pictures on this page show the real program. Click a picture to see it larger.

**On this page:** [Download](#download-rengine-for-windows) · [What you can do](#what-you-can-do) · [The editor](#the-editor-at-a-glance) · [Your first game](#your-first-game) · [Your own world](#build-your-own-world) · [AI](#with-or-without-ai) · [Build together](#build-together) · [Send your game](#send-your-game) · [Keys](#keys-and-shortcuts) · [Graphics](#graphics-and-speed) · [Check the download](#check-the-download) · [Known limits](#known-limits) · [For developers](#getting-started)

## [Download REngine for Windows](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe)

**Runs on:** 64-bit Windows 10 (version 1809 or newer) and Windows 11 with a graphics card that supports DirectX 12 or Vulkan. Not sure about your graphics card? Setup looks at it and tells you if it is not good enough. You do not need to install anything else, and you do not need an account.

1. Download [REngine-Setup.exe](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe), about 26 MB. Your browser may warn you about the file and ask whether you want to keep it, because REngine has no paid signature yet. If you got it from this page, keep it.
2. Open the file. Windows may show “Windows protected your PC” for the same reason. Click “More info”, then “Run anyway”. [How to check the file first](#check-the-download)
3. Press **Install**. When you read “REngine is ready”, press **Open REngine**.

![Setup of REngine with the folder, two choices and the button for installing](docs/images/setup.jpg)

Would you rather not install anything? Take the [ZIP file without installation](https://github.com/SametEge/REngine/releases/latest/download/REngine-Portable.zip), extract all of it and open `rengine_editor.exe`. There are also the [SHA256SUMS](https://github.com/SametEge/REngine/releases/latest/download/SHA256SUMS) for checking and [all versions](https://github.com/SametEge/REngine/releases).

### The start page

This is what you see first. If the words are in another language, press **English** at the bottom left.

![The start page with the words Welcome to REngine, the first steps and a list of optional tools](docs/images/welcome.jpg)

| Press | And you get |
| --- | --- |
| **Start with a course** | A small game that already works. It is the best way to begin |
| **New project** | A choice of three beginnings: an empty world, the small game, or **Pine Ridge**, a camp in the forest |
| **My projects** | The projects you worked on before |
| **Open project** | A project folder from another place on your computer |
| **Join a room** | The project of a friend who has invited you |

The tools on the right are optional. You can connect them later or never.

## What you can do

| You want to | What REngine gives you | Guide |
| --- | --- | --- |
| Build a world | Simple shapes, a sun, colors, groups and scenes, and **Undo** for every step | [Your first game](docs/guide/first-game.md) |
| Use your own things | Drag models (GLB, glTF), pictures (PNG, JPEG) and sounds (WAV) into the window | [Bring in your own model](docs/guide/first-game.md#8-bring-in-your-own-model) |
| Get help from an AI | Say in the chat what should change, look at the preview and decide | [AI](docs/guide/ai.md) |
| Make a new 3D model | Describe it to Meshy, a service on the internet that costs credits, or let the free program Blender make a simple one on your computer | [Models from Meshy and Blender](docs/guide/ai.md#3d-models-from-meshy-and-blender) |
| Teach the chat something | Add a skill, a text with instructions, and call it by its name | [Skills](docs/guide/skills.md) |
| Build with friends | Work on one project at the same time | [Rooms](docs/guide/room.md) |
| Finish your game | One ZIP file for a friend, or a folder for Steam or the Epic Games Store | [Export](docs/guide/export.md) |
| Fit REngine to your computer | Choose the graphics card, the quality and how many pictures it draws per second | [System](docs/guide/system.md) |

## The editor at a glance

Everything happens in one window. The numbers in the picture belong to the table below it.

![The editor with a number from 1 to 8 on each of its parts](docs/images/editor-parts.jpg)

| | Part | What it is for |
| --- | --- | --- |
| 1 | **Projects**, **Save** | Go back to your projects, or save this one. A star after the word means that there is something new to save |
| 2 | **Undo**, **Redo**, **Edit**, **Play** | Take a step back or forward, and change between building and playing |
| 3 | **Export**, **Room**, **AI Account** and the gear | Finish the game, build with friends, connect an AI, and open the settings |
| 4 | **Scene** | The list of everything in your world. The plus adds something new, and the field below finds a thing by its name |
| 5 | The 3D view | Your world. With **Move**, **Rotate** and **Scale** you change the chosen thing by pulling at its colored handles |
| 6 | **Inspector** | Everything about the chosen thing: its place, size and color, its sound and its role in the game |
| 7 | **Project Files** | Your own models, pictures and sounds. **Import** adds a file |
| 8 | **Chat** | Here you write to an AI, if you want one |

You look around with the mouse:

| What you do | What happens |
| --- | --- |
| Click a thing | You choose it, and the **Inspector** shows it |
| Drag a thing | It moves over the ground |
| Hold the right button and move the mouse | The view turns |
| Turn the wheel | You come closer or go farther away |
| Hold the wheel and move the mouse | The view slides |

Are you lost? Click the curved arrow above the scene. Its name is **Reset camera**.

## Your first game

**Collect and finish** is a small game that already works. You change it until it is your own. [The guide](docs/guide/first-game.md) shows every step and what you see after it.

| 1. Choose the template | 2. Move a coin and add a new one |
| --- | --- |
| ![The page for a new project with the chosen template, a name and three coins](docs/images/first-game-1-template.jpg) | ![The editor with a small island, yellow coins on a path and a green gate](docs/images/first-game-2-editor.jpg) |
| 3. Press **Play** and collect the coins | 4. Go through the gate and win |
| ![The game while playing, with the blue ball and the score above the scene](docs/images/first-game-3-play.jpg) | ![The end of the game with the words You won and the full score](docs/images/first-game-4-won.jpg) |

1. Press **Start with a course** and choose **Collect and finish**. You see this button when REngine is new. On another day, press **New project** instead. Type a name for your game and press **Create project**.
2. Drag a coin to another place. Then press **+ Add a coin** on the left and **Add the rule** on the right. Now the new coin counts too.
3. Press **Play**. Walk with W, A, S and D or with the arrow keys, hold Shift to run, or click the place where the ball should go.
4. Collect all coins and go through the green gate. You read “You won!” and your score. Press Esc, and everything is back where it was before.
5. Press **Save**. On another day you find your game on the start page under **My projects**.

You have just used a rule. Games are full of them, and most rules have the same three parts:

| Part | What the rule of a coin says |
| --- | --- |
| Event | The player touches this coin |
| Condition | It is not collected yet |
| Action | The coin disappears, and the score goes up |

## Build your own world

- **Shapes:** The plus beside **Scene** adds a cube, a sphere, a cylinder, a cone or a plane. The whole camp in the picture at the top is made of such shapes.
- **Colors:** Choose a thing and click a color in the **Inspector**.
- **Sun:** Every scene has one sun. Choose any thing, look for **Add a component** in the **Inspector** and tick **Sunlight**. Now you can set how bright the sun is, where it stands and how high. A low sun makes an evening.
- **Groups:** Put many things into one group with Ctrl + G. Then you move a whole tent in one go.
- **Roles:** Any thing can become the player, the finish or something to collect. The buttons for this are in the **Inspector**.
- **Scenes:** A project can hold up to 32 scenes. The one with the star (★) goes into the finished game.
- **Mistakes:** **Undo** remembers the last 128 steps.

### Your own models, pictures and sounds

Drag a file from the File Explorer into the scene. When you read “Place here”, let go. This blue crystal came into the game that way. Its file is now in the list at the bottom left.

![A blue crystal beside the path of the game, and its file in the list of the project](docs/images/import.jpg)

| Your file | Where you drop it | Which files work | How big it can be |
| --- | --- | --- | --- |
| 3D model | On any place in the scene | GLB, or glTF with everything in one file | 64 MB |
| Picture | On a thing. It covers this thing like paint | PNG, JPEG | 4096 × 4096 pixels |
| Sound | On a thing. It starts when the game starts | WAV with 16 bit | 16 MB |

No model yet? Take [our crystal](crates/rengine_runtime/tests/fixtures/Kristal.gltf) and press “Download raw file” on its page. [The list of limits](docs/guide/system.md#files-and-projects) says what helps with other kinds of files.

## With or without AI

You decide how much AI you want. An AI only makes suggestions. Your project changes when you press **Apply**, and **Undo** takes it back.

| | What you need | What you do |
| --- | --- | --- |
| Without AI | No account and no internet | Build, play, save and export everything by hand |
| With an account | An account or a key from an AI service, or an AI on your own computer, for example with Ollama | Write in the chat what should change |
| With your AI program | Claude Code, Codex, Cursor or Antigravity on your computer | Talk to that program. It works in the project that is open in REngine |
| With your own skill | A text file with the name `SKILL.md`, and an account for the chat | Drag it into REngine and use it in the chat |

An AI service can charge you for its answers. REngine itself has no accounts and sells nothing.

This version has not been tried with a real AI account yet. In the pictures below, small sample programs on our own computer play the part of the AI. The windows, the previews and the buttons are real.

### Write your wish in the chat

Press **AI Account** at the top and connect an account or a key. REngine can talk to ChatGPT, OpenRouter, OpenAI, Anthropic, Gemini, Ollama and other services that work like OpenAI. [This table](docs/guide/ai.md#what-an-account-is-for) says what each of them needs.

![The window Accounts & tools with two buttons to sign in and a part for a key below them](docs/images/ai-account.jpg)

1. Write in the chat what you want and press **Send**.
2. The scene shows the changes as a preview. **View diff** lists them one by one.
3. Press **Apply** to keep them, or **Discard** to drop them.

![The chat with a wish and its answer, four lanterns in the scene as a preview, and the buttons Apply and Discard](docs/images/ai-chat.jpg)

Here somebody asked for four lanterns along the path and for evening light. The suggestion has 17 changes, and one click keeps or drops all of them. One answer can hold up to 64.

### Use the AI program you already have

Claude Code, Codex, Cursor and Antigravity are programs of their own. One of them can work in the project that is open in REngine, and REngine needs no key for it.

1. Click the gear at the top right, open **Accounts** and press **Connect skill**.
2. Press **Connect** beside your program.
3. Start the program in the folder of your project and tell it what you want.

![The window AI programs with the switch for the access, the found programs and the button Connect](docs/images/ai-programs.jpg)

The change appears in REngine with the name of the program. Again you decide with **Apply** or **Discard**.

![A suggestion with the name Claude Code: four lanterns beside the path of the small game, and the buttons Apply and Discard](docs/images/ai-proposal.jpg)

You also decide what the program may do: read the project, suggest changes, test the game and check the export. In our trials Claude Code and Codex found REngine and connected to it. Nobody has seen Cursor or Antigravity connect yet. [The guide](docs/guide/ai.md#use-claude-code-codex-cursor-or-antigravity) has the steps for each of the four.

### Teach the chat with a skill

A skill is a text file that tells the chat how to do one thing well. You get skills from other people, or you write your own with a program like Notepad.

Drag the skill onto the window. REngine shows you what it may suggest before anything is added. A skill cannot run programs, go online or see passwords.

![The preview of a skill with its author, what it may suggest and the button Add skill](docs/images/skill-preview.jpg)

After **Add skill** you call it in the chat with a slash and its name:

```text
/cozy-camp Build it in the middle of the scene. Keep the daylight.
```

![The chat with the call of the skill, and a camp with a fire, seats and three trees as a preview](docs/images/skill-chat.jpg)

This skill is [an example that you can take](docs/examples/skill/SKILL.md). [The guide for skills](docs/guide/skills.md) shows how you write one yourself.

### What leaves your computer

| When | Who gets something | What |
| --- | --- | --- |
| You build, play, save or export | Nobody | Everything stays on your computer |
| You press **Send** in the chat | The AI service you connected | Your message and your conversation so far. Your scene, if it is attached: names, shapes, places, sizes and colors. The skill you use, and the names and short descriptions of your other skills |
| You connect an AI program | The company behind it | What the program reads in your project |
| You order a model from Meshy | Meshy | Your description of the model |
| You are in a room | The people in the room | The project, but never your chat or your keys |

Before the first message about a project REngine shows you what will be sent and asks you. Windows keeps your keys, and they are never in a project or in a finished game. [The guide for AI](docs/guide/ai.md#what-is-sent-and-to-whom) has the full list.

## Build together

1. Press **Room** at the top and type your name. Choose **Computers in my network** and press **Open the room**.
2. Open **Invite** and decide what the new person can do: **Can edit** or **Can only look around**. Below that you choose how long the link works and how many people it lets in.
3. Press **Create and copy link** and send the link to your friend.
4. Your friend needs REngine too, in the same version. A click on the link does nothing, so your friend copies it, presses **Join a room** on the start page, pastes the link, writes a name and presses **Join**.

![The part Invite with the choice what the new person can do, how long the link works and the button for the link](docs/images/room-invite.jpg)

The yellow sentence is there because this room was open for one computer only, just for the picture. You do not see it if you choose **Computers in my network**.

From now on everybody sees at once what the others change. In this picture Elif has chosen the tent, so the name Elif stands above it.

![Two people in the same scene: the card In the room and the name Elif above the tent](docs/images/room-together.jpg)

- Ctrl + Z takes back only your own changes, never those of the others.
- If two people change the same thing at the same moment, a card asks which version stays.
- An invitation works like a password: whoever has the link gets in. You can withdraw it.

The room is on your own computer, and there is no server in between. In the same network your friends only need the link. For friends somewhere else you need a private network (VPN) or a setting in your router. [The guide for rooms](docs/guide/room.md) explains both.

For these pictures two editors ran on one computer. Nobody has tried a room between two computers yet, so begin with a copy of your project.

## Send your game

Press **Export**, choose where the game goes and press **Save and check**. If everything is saved already, the check begins by itself. REngine looks for missing files, broken links and private data, and an automatic player tries your game once.

![The window for the export with its three targets and the results of the check](docs/images/export-check.jpg)

Then press **Export** in this window. REngine packs everything into one ZIP file, starts the finished game once and tests it.

![The finished export with the size of the game and the button Show in folder](docs/images/export-ready.jpg)

Your friend clicks the ZIP file with the right mouse button, chooses “Extract All” and opens the program with the name of the game in the new folder. This needs no REngine, no account and no internet:

![The finished game in a window of its own, with the score at the top and the keys at the bottom](docs/images/game.jpg)

Windows shows your friend the same warning as you saw for REngine. [Here](docs/guide/export.md#what-your-friend-sees-on-windows) you find what to say about it.

For Steam and the Epic Games Store you get a folder with instructions. You upload it yourself with your own account. Both stores want contracts and personal data, and Steam asks for a fee for every game. If you are under age, do this together with an adult. [The guide for exports](docs/guide/export.md) goes through all of it.

## Keys and shortcuts

In the editor:

| Keys | What they do |
| --- | --- |
| Ctrl + S | Save |
| Ctrl + Z, Ctrl + Y | Take a step back, take it forward again |
| Ctrl + C, Ctrl + V | Copy the chosen thing and paste the copy |
| Ctrl + D | Make a second one of the chosen thing |
| Ctrl + G, Ctrl + Shift + G | Make a group, take a group apart |
| Ctrl + click in the list of the scene | Choose several things |
| Del | Delete the chosen thing |
| F | Go to the chosen thing |
| W A S D | Fly through the scene while the mouse is over it. E goes up, Q goes down, and Shift makes you faster |
| Shift + Enter | Begin a new line in the chat. Enter alone sends the message |
| Ctrl + , | Open the settings |
| Esc | Stop the game and go on building |

In a game:

| Keys | What they do |
| --- | --- |
| W A S D or the arrow keys | Move |
| Shift | Run |
| Space | Jump, if the player is a character |
| Left mouse button | Go to the place that you click |
| Right mouse button | Turn the camera |
| Mouse wheel | Come closer or go farther away |
| Esc | Open the menu of a finished game |
| F11 | Show a finished game on the full screen |

## Graphics and speed

Click the gear and open **Graphics**. This page shows which graphics card REngine uses and how fast it draws. FPS is the number of pictures in one second. The more, the smoother.

![The page Graphics in the settings, with the graphics card in use, the measured numbers and four steps of quality](docs/images/graphics.jpg)

REngine suggests a quality for your computer. If the scene is slow, choose a lower one or make the **Resolution** smaller. If a new graphics card or **Interface** shows a wrong picture, wait a moment: without your answer the old one comes back.

We measured these numbers with the small graphics unit inside an AMD Ryzen 5 7500X3D, not with a separate card:

| What was drawn | Size of the picture | FPS |
| --- | --- | --- |
| The camp **Pine Ridge**, 83 objects | 1600 × 900 | 302 |
| 2,988 moving objects, quality **Low** | 1920 × 1080 | 178 |
| 2,988 moving objects, quality **Medium** | 1920 × 1080 | 133 |
| 2,988 moving objects, quality **High** | 1920 × 1080 | 108 |
| 2,988 moving objects, quality **Ultra** | 1920 × 1080 | 57 |

A test program drew them with Direct3D 12 and without a window. The whole editor with its panels was not measured. [More numbers](docs/guide/system.md#how-fast-it-is)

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

[The full list](docs/guide/system.md#known-limits) says for each limit what you can do about it. Does something not work, or is something missing? [Tell us](https://github.com/SametEge/REngine/issues/new/choose).

<a id="getting-started"></a>

## Build from source

This part is for developers. REngine is written in Rust. You need Git, Rust and the C++ build tools of Visual Studio:

```powershell
git clone https://github.com/SametEge/REngine.git
cd REngine
cargo build --workspace --locked
cargo run --locked -p rengine_editor
```

[CONTRIBUTING.md](CONTRIBUTING.md) shows how to install the tools, how to test REngine, and what to know about Linux.

## Architecture, contributing, license

- [How REngine is built](docs/ARCHITECTURE.md): the packages, the file formats and the borders between them.
- [How to contribute](CONTRIBUTING.md): build, test, translate and send a change.
- [How to report a security problem](SECURITY.md).

Thanks to [Mustafa](https://github.com/mustafaeneskayaeng), who found gaps in the skills, the AI connections, the logos and the interface of REngine.

REngine is free. You can use it under the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), whichever you prefer.
