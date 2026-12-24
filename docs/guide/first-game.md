# Your first game

[Türkçe](first-game.tr.md)

You are going to build a small 3D game. A blue ball collects four coins and goes through a green gate. You write no code and you need no account. At the end you have a file that you can send to a friend.

Words in bold are names that you see in REngine. Sentences in quotes are what REngine or Windows tells you.

## What you need

- A computer with 64-bit Windows 10 (version 1809 or newer) or Windows 11.
- A graphics card that supports DirectX 12 or Vulkan. You do not have to look this up. If your card is not enough, Setup tells you.
- A mouse with a wheel.

## 1. Open REngine

1. Download [REngine-Setup.exe](https://github.com/SametEge/REngine/releases/latest/download/REngine-Setup.exe) and open it.
2. Your browser may ask whether you want to keep the file. Keep it. Windows may show “Windows protected your PC”, because REngine has no paid signature yet. Click “More info”, then “Run anyway”.
3. Press **Install** and wait until you read “REngine is ready”. Then press **Open REngine**.

Did you take the ZIP file instead? Extract all of it and open `rengine_editor.exe`.

![Setup of REngine with the button for installing](../images/setup.jpg)

You see the start page with the words “Welcome to REngine”. If they are in another language, press **English** at the bottom left.

## 2. Create the project

A project is a folder on your computer with everything that belongs to your game.

1. Press **Start with a course**. You see this button when REngine is new. On another day, press **New project** on the left instead.
2. Press **Collect and finish**. This is a small game that already works. You are going to change it.
3. Click the field below **Project name**, delete the name that is there and type a name for your game, for example “Coin Run”. Your friend will see this name too.
4. Leave **Coins at the start** at 3.
5. Press **Create project**.

![The page for a new project: the template with the coins is chosen, the name is Coin Run and three coins are set](../images/first-game-1-template.jpg)

You see a small island with a path, three yellow coins and a green gate. The blue ball in front is the player.

## 3. Look around

![The editor with the list of the scene on the left, the island in the middle and the inspector on the right](../images/first-game-2-editor.jpg)

- On the left is **Scene**, the list of everything in your game.
- In the middle is the scene itself.
- On the right is **Inspector**. It shows everything about the thing that you clicked last.

Move the mouse pointer to the middle and try this:

| You do | What happens |
| --- | --- |
| Hold the right mouse button and move the mouse | The view turns |
| Turn the wheel | The view comes closer or goes away |
| Press the wheel, hold it and move the mouse | The view slides |

Are you lost? Click the curved arrow above the scene. It is called **Reset camera**. Then you see the ball, the coins and the gate again.

There is also a chat for AI. You do not need it for this game.

## 4. Move a coin

The three coins lie in one straight line. That is too easy.

1. Press the left mouse button on the coin in the middle and hold it.
2. Move the mouse to the side. The coin comes along. Let go while it is still on the island, because the ball cannot leave the island.
3. Look at the right side. “Coin 02” is the name of this coin. The numbers next to **Position** say where it is.
4. Press **Undo** at the top. The coin jumps back. You can take back every step like this.
5. Now move the coin to the side again.

## 5. Add a fourth coin

1. Press **+ Add a coin** on the left. “Coin 04” appears in the place that is free now.
2. On the right you read “It gives no points until you add the rule.” Press **Add the rule**.

Above that you can read what the rule says. It has three parts, and rules in many games work the same way:

- Event: the player touches the coin.
- Condition: the coin is not collected yet.
- Action: the coin disappears and the score grows.

## 6. Play and win

1. Press **Play** at the top. You see “Score 0 / 4”.
2. Move the ball with the keys W, A, S and D or with the arrow keys. Hold Shift to run. You can also click a place on the ground, and the ball goes there.
3. Collect all four coins and go through the green gate. The gate waits until you have every coin.

![The game while playing: the ball is on its way and the score is above the scene](../images/first-game-3-play.jpg)

You see “You won!” and your score, four out of four.

![The end of the game with the words You won and the score 4 of 4](../images/first-game-4-won.jpg)

Press **Stop** or the Esc key. The ball and the coins are back in their places. Playing does not change your project.

## 7. Save

Press **Save** at the top. You see “Project saved.”

A star behind the word on this button means that there is something new to save. You can also save with the keys Ctrl and S.

## 8. Bring in your own model

A model is a 3D object from another program, for example from Blender. REngine opens `.glb` files, and `.gltf` files that have everything in one file.

You have no model? Take our blue crystal: open [Kristal.gltf](../../crates/rengine_runtime/tests/fixtures/Kristal.gltf) and press “Download raw file” at the top right of that page.

1. Open the folder with your file. Put its window next to REngine, so that you see both.
2. Drag the file onto the island, beside the path. When you read “Place here”, let go.

You see “Placed Kristal.gltf in the scene.”, and the crystal stands on the island.

![A crystal beside the path, and its file in the list of the project](../images/import.jpg)

The file is now also in the list **Project Files** on the left. You can drag it from there into the scene again. **Import** adds a file to this list without dragging.

## 9. Send the game to a friend

1. Press **Export** at the top. A window opens. **Send to a friend** is already chosen.
2. Press **Save and check**. REngine saves the project, looks for mistakes and plays the game once by itself. If everything was saved already, it does that without the button.

![The window for the export after the check, with one warning](../images/export-check.jpg)

You read “1 warning. The game can still be exported.” The warning says that your game has no paid signature either. Your friend will see the same question from Windows as you did in step 1.

3. **Folder for the finished game** shows where the file goes. If you change nothing, it is your folder for downloads.
4. Press **Export**. REngine packs the game, starts it once without a window and tests it. This can take a few minutes.
5. Wait for **The game is ready** and press **Show in folder**.

![The last page of the export with the place of the finished file](../images/export-ready.jpg)

The ZIP file has the name of your game. Send it to your friend. [What your friend sees on Windows](export.md#what-your-friend-sees-on-windows) shows the next three steps: extract the file, open the program and answer the question of Windows.

Your friend needs the same kind of computer as you, but no REngine, no account and no internet. We have tried finished games only on the computer that made them so far. If yours does not start somewhere else, [tell us](https://github.com/SametEge/REngine/issues/new/choose).

## If something does not work

| What you see | What helps |
| --- | --- |
| The score says 3 at the end, not 4 | The new coin has no rule. Stop the game, click the coin and press **Add the rule**. |
| The gate does nothing | One coin is missing. Look at the score. |
| The ball does not reach a coin | The coin is not on the island. Stop the game and move the coin. |
| You did something wrong | Press **Undo**, as often as you need. |
| REngine does not take your file | It takes `.glb` and `.gltf` models, `.png` and `.jpg` pictures and `.wav` sounds. [This table](system.md#files-and-projects) shows how big they can be. |
| The export stops with a problem | Read the line with the red sign. It names the thing that is wrong. Correct it and check again. |

## What next

To go on another day, start REngine and choose your game in **My projects**.

- [Let an AI help you](ai.md)
- [Teach the AI how you work](skills.md)
- [Build together with friends](room.md)
- [Everything about finished games, also for Steam and Epic](export.md)
- [Graphics, computers and known limits](system.md)
