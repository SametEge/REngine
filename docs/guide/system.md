# System requirements and known limits

[Türkçe](system.tr.md)

This page says which computer you need, what was really tried and what does not work yet.

"Tried" means: it ran on a real computer. If something was only tested by a program, or never, this page says so.

## What your computer needs

| | Needed | Really tried |
| --- | --- | --- |
| Windows | 64-bit Windows 11, or Windows 10 version 1809 or newer | Windows 11 Pro, build 26300 |
| Processor | 64-bit, from Intel or AMD | AMD Ryzen 5 7500X3D |
| Graphics | A card or built-in graphics with DirectX 12 or Vulkan | GeForce RTX 5070, and the Radeon graphics inside the processor |
| Memory (RAM) | Nobody measured the smallest amount | 16 GB |
| Free space | About 90 MB, and room for your games | A normal drive with much more space |
| Screen | The window needs at least 900 × 540 pixels, with a Windows scale of 100% | Windows from 900 pixels wide. The smallest height was only checked in pictures |
| Internet | Not for building, playing and exporting. You need it for AI accounts, for Meshy (a service that makes 3D models) and for friends in another network. | Building and exporting without an account |

You do not have to install anything else. Two extras need their own program: the Blender tools need Blender 4.2 or newer, and **Sign in with ChatGPT** needs the Codex program.

**Which Windows do I have?** Press **Win+R**, write `winver` and press **Enter**.

Setup looks at the Windows version, the free space and the graphics card before it finishes. If something is missing, it tells you.

**What if no graphics card works?** REngine tries Vulkan, Direct3D 12 and OpenGL, one after the other. Direct3D 12 is a part of DirectX 12. If nothing works, the processor draws the picture. That is slow, but you can still open and save your project. An exported game does the same, with fewer details and without shadows.

## How big it is

| File | Size |
| --- | --- |
| `REngine-Setup.exe` | about 26 MB |
| `REngine-Portable.zip` | about 22 MB |
| REngine after the installation | about 81 MB |
| The program inside each game that you export | about 5 MB in the ZIP. Your models, pictures and sounds come on top. |

## How fast it is

FPS is the number of pictures in one second. The more, the smoother.

These numbers come from the graphics that are built into the Ryzen processor above. It is the slower one of the two that were tried.

| What was drawn | Size of the picture | Direct3D 12 | Vulkan |
| --- | --- | --- | --- |
| The Pine Ridge template, 83 objects | 1600 × 900 | 302 FPS | 203 FPS |
| 2,988 moving objects, quality **Low** | 1920 × 1080 | 178 FPS | 124 FPS |
| 2,988 moving objects, quality **Medium** | 1920 × 1080 | 133 FPS | 95 FPS |
| 2,988 moving objects, quality **High** | 1920 × 1080 | 108 FPS | 81 FPS |
| 2,988 moving objects, quality **Ultra** | 1920 × 1080 | 57 FPS | 53 FPS |

The GeForce RTX 5070 drew a very large scene with 21,248 objects in 3840 × 2160. With Vulkan it reached 215 FPS while nothing moved, and 166 FPS while everything moved. Other programs kept the card busy during this test, so a free card can do more.

For the 2,988 objects REngine used 50 to 241 MB of graphics memory, depending on the quality.

A test program drew these pictures without a window. The editor with all its panels was not measured. You find the numbers of your own computer under **Settings** › **Graphics**. A click on the gear at the top right opens the settings. Switch on **Numbers in the 3D view** to see them while you work.

![The page Graphics in the settings, with the graphics card in use, the quality and the measured numbers](../images/graphics.jpg)

## Known limits

This is the whole list. The first table is the most important one. The exact limits of a skill and of a room stand in their own guides.

### Missing or not tried yet

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| REngine has no digital signature. | Windows does not know who made it and shows a warning. With Smart App Control it may not start at all. | [Check the file](../../README.md#check-the-download). Then choose **More info** and **Run anyway**. Do not switch off a protection for REngine. |
| Nobody tried it on a fresh Windows. | Setup and exported games only ran on the computer on which REngine is made. Something could be missing on yours. | [Tell us](https://github.com/SametEge/REngine/issues/new/choose) if it does not start. |
| Nobody tried a room with two real computers. | So far two editors in two windows on one computer worked together. | Keep a copy of your project folder until you have seen that it works. |
| Nobody tried separate AMD cards or Intel graphics. | They should work with DirectX 12 or Vulkan, but there is no proof. | If the picture looks wrong, choose another **Interface** under **Settings** › **Graphics**. |
| Nobody tried a computer with an ARM processor. | Windows 11 can run many programs for Intel and AMD there. Nobody knows whether REngine works too. | Use a computer with an Intel or AMD processor. |
| There is nothing for macOS and Linux. | GitHub builds the code there to check it, but nobody has started REngine there. | Use a computer with Windows. |
| Nobody tried this version with a real AI account. | The tests replace the AI services and Meshy with stand-ins. | Read every request for approval before you accept it. |

### Windows and Setup

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| REngine does not update itself. | It does not tell you about a new version. | Look at the [download page](https://github.com/SametEge/REngine/releases) and run the new Setup. Your projects and settings stay. |
| Setup installs for one Windows account. | Other people on the same computer do not see REngine. | Run Setup in each account. |
| The portable copy uses the same settings as the installed one. | Both show the same projects and accounts. | Nothing. They are kept in `%LOCALAPPDATA%\REngine`. |
| The first start can take longer. | In one trial it took about 10 seconds. After that it took less than one second. | Wait a moment. |
| A screen reader cannot read REngine or Setup. | People who cannot see the screen cannot use the editor. | Only Setup works without a window: `REngine-Setup.exe --quiet` |

### Files and projects

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| Models have to be GLB, or glTF with everything inside. | FBX, OBJ and Blender files do not open. | Open the model in Blender and export it as glTF Binary (`.glb`). |
| Pictures have to be PNG or JPEG, up to 4096 pixels wide and high. | Larger pictures are refused. | Make the picture smaller first. |
| Sounds have to be WAV with 16 bit, up to 16 MB. | MP3 and OGG do not open. | Save the sound as WAV with a sound program. |
| One file can have 64 MB. A project can have 32 files with 256 MB together, 32 scenes, and 16 MB in its file `scene.json`. | More does not fit. | Import only what the game needs. |
| **Undo** remembers the last 128 steps. | Older steps stay as they are. The steps are gone when you open another project or enter a room. | Copy the project folder before you try something big. |
| A file that you remove from the project stays in the folder `assets`. | The project folder stays large. | Nothing. A finished game only gets the files that it uses. |
| The window waits while a project opens or is saved. | Opening a project with 86 MB took 0.2 seconds. | Wait a moment. |
| Names that begin with Ç, İ, Ö, Ş or Ü stand after Z. | The list looks unsorted. | Use the search above the list. |
| The folder is a part of the name of an object. | When you rename an object, you see something like `Trees / Pine 3`. | Only change the part behind the slash. |

### Building a game

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| Things do not fall, roll or push each other. | A stack of boxes stands still. Walls and other obstacles do stop the player. | Build the game with walking, jumping, collecting and a finish. |
| There is no window for making animations. | Only a character that brings its movements with it can walk. | Make the movements in Blender or let Meshy make a character. |
| You cannot write your own rules or choose your own keys. | There are rules for collecting and for the finish. The player moves with WASD or ZQSD and the arrow keys. | Use the rules that are there. |
| A scene has one sun and no lamps. | You cannot light the inside of a house. | Set the sun low and use bright colors. |
| A copied scene is on its own. | A later change in one copy does not reach the other one. | Finish the scene first, then copy it. |
| A click hits the box around a model. | You can hit a model beside its visible shape. | Click its name in the list of the scene. |

### Finished games

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| A finished game has only one scene. | There are no levels one after another. | Choose the scene with **Make this the first scene**. |
| Finished games only run on 64-bit Windows 10 and 11. | A friend with a Mac or a phone cannot play. | Show the game on your computer. |
| Finished games have no signature either. | Your friend sees the same warning as you did. | Tell your friend [what to do](export.md#what-your-friend-sees-on-windows) before you send the game. |
| A virus scanner can hold back a new game. | The export stops, or your friend cannot open the game. | REngine tells you if this may be the reason. Then try again. |
| A game has the icon of REngine. | It does not get a picture of its own. | Nothing yet. |
| The menu of a game can only switch the sound on and off. | It has no volume, no quality settings and no choice of the graphics card. | Use the volume of Windows. |
| The automatic test is not a person. | It can see that a game can be won. It cannot see if the game is fun. | Play it once from start to end yourself. |
| The search for private data only knows common forms. | It finds usual keys, folder names and the place in a photo. It does not read text in pictures. | Look at your files yourself before you share the game. |
| Nobody has uploaded a game from REngine to Steam or Epic yet. | REngine makes the folder and the instructions. The pages of the stores can look different. | Try it first with a version that only you can see. |

### AI and skills

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| Without an account the chat only knows a few commands. | It can place or shrink a model that you attached, or put a picture on an object. | Do the rest by hand, or [connect an account](ai.md). |
| An AI makes mistakes. | A proposal can be wrong, also when it sounds sure. | Look at the preview before **Apply**. **Undo** takes it back. |
| A scene with more than 4,096 objects takes no proposals. | The AI and AI programs cannot change anything there. | Change this scene by hand, or build several smaller scenes. |
| With **Sign in with ChatGPT** REngine has to switch off the tools of the Codex program by their names. | A newer Codex can have a tool that REngine does not know. REngine then stops the answer, but the tool may already have begun. | If you do not want this risk, connect another account. |
| A skill is only text, and a chat uses one at a time. | Programs inside a skill do not run, and long skills are not sent completely. | [The guide about skills](skills.md#what-is-not-allowed) has all limits. |
| A skill names its author and version itself. | Nobody checked that. | Only install skills from people whom you trust. |
| Skills stay on your computer. | They are not in the project folder and not in a room. | Install the skill again on the other computer. |

### AI programs

Claude Code, Codex, Cursor and Antigravity can work in your open project. [This page](ai.md) shows how.

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| Nobody has seen Cursor and Antigravity use the connection. | REngine writes the entry, and the entry works when it is started directly. Nobody knows yet whether the program really loads it. | Look in the settings of the program whether REngine is in its list. |
| Nobody had a real chat with any of the four. | Claude Code and Codex connected in a trial without an account. | Begin with a small request in a copy of your project. |
| A program can only take back its own last change. | It cannot do that after somebody changed the scene, and never in a room. | Use **Undo** yourself. |
| In a room a change can still be refused after you accepted it. | The program believes that its change is there. You see a card instead. | Tell the program what you decided. |
| REngine does not change a JSON settings file with comments. | The connection is not written, and your file stays as it is. | Choose **Copy entry** and add it by hand. |
| Programs do not reach a REngine that runs as administrator. | They cannot connect. | Start REngine in the normal way. |
| Play pauses while the window is minimized. | A program that tests the game has to wait. | Leave the window open. |

### Working together

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| There is no server in between. | Friends in another network do not get in by themselves. | Use a private network (VPN) or port forwarding. [The guide about rooms](room.md#friends-in-another-network) explains both. |
| The room closes with the editor of its owner. | The others go on in their own copy. They come back by themselves when the room opens again. | Leave the editor open. If you know command lines: `rengine_server.exe` in the program folder keeps a room open without the editor. |
| A room takes 16 people at the same time, and not every size of project. | Nobody else gets in, and larger things do not reach the others. | [This table](room.md#limits) shows all numbers. |
| Some things reach the others later. | A new model from an AI looks like a box to them until you accept it. A new campfire only flickers for them when they enter the room again. | Nothing. |
| An invitation ends by the clock of the computer with the room. | If this clock is wrong, the link ends too early or too late. | Let Windows set the clock by itself. |
| If two people change the same thing, one has to decide. | The question ends when you leave the room. Then the version of the other person stays. | Decide with **Use mine** or **Keep theirs** before you leave. |
| After 24 wrong tries an address has to wait 60 seconds. | People behind the same router share this limit. | Wait one minute and use the newest link. |
| Closing the editor can take 2 to 3 seconds. | That happens if the other side does not answer. | Wait a moment. |
| Nobody tried a power cut. | Only a program that was ended by force was tried. Its work was still there. | Save your project now and then. |

### Graphics

| Limit | What it means for you | What you can do |
| --- | --- | --- |
| There is no DLSS, no FSR 2 or later and no ray tracing. | REngine draws light and shadows in a simpler way. | Choose a smaller **Resolution** under **Settings** › **Graphics** if it is too slow. |
| The full memory of AMD and Intel cards is not shown. | You only see how much REngine uses. | The Task Manager of Windows shows the rest. |
| A driver that hangs stays in the memory. | REngine goes on without it. | Close REngine and open it again. |

## Licenses

REngine is free. You can use it under the [MIT License](../../LICENSE-MIT) or the [Apache License 2.0](../../LICENSE-APACHE), as you prefer.

It contains the work of many other people: almost 400 packages. Their names and license texts are in the folder `licenses`, beside the program. A game that you export gets its own list.
