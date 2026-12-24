# Turn your project into a game

[Türkçe](export.tr.md)

An export turns your project into a program of its own. Your friends can play it without REngine. This guide shows how you check your project, how you send the game to a friend, what your friend sees on Windows, and what is left to do for Steam and the Epic Games Store.

REngine uploads nothing. An export needs no account and no internet.

## Before you start

- Play your game once from the beginning to the end.
- Stop Play. If a suggestion of the AI is still open, apply or discard it first.
- You need a project of your own. The example scene has no project folder, so it cannot be exported.
- Only the start scene becomes the game. Click the name of the scene on the left to see the list of scenes. The start scene has a star (★) there. To choose another one, open it and press **Make this the first scene** in the same list. Other scenes, hidden objects and files that the start scene does not use stay out.

## Check the project

1. Press **Export** at the top.
2. Choose where the game goes: **Send to a friend**, **Steam** or **Epic Games Store**.
3. Choose the **Language of the game menu** and the **Folder for the finished game**. At first this is your folder Downloads.
4. Press **Save and check**. If everything was saved already, the check begins by itself when the window opens.

REngine now looks for missing files, broken links and private data. An automatic player also plays the start scene once.

![The window Export with the three targets and the results of the checks](../images/export-check.jpg)

### Problems and warnings

| | A problem | A warning |
|---|---|---|
| What REngine says | “1 problem stops the export.” | “1 warning. The game can still be exported.” |
| What it means | The game would not work, or it would give away a secret | The game works, but look at it once more |
| Examples | The start scene is empty. The file of a model is missing or was changed outside REngine. A file contains something that looks like a secret key. For Steam: a number is missing | Other scenes stay out. There is no player. There is nothing to collect and no finish. The automatic player found no way to a coin. A photo contains the place where it was taken. The program has no paid signature |

Every result says what you can do. Repair it and press **Check again**. You can always export with warnings.

The automatic player is not a person. If it found no way, play this part yourself. Maybe there is a way that it did not see.

## Send the game to a friend

1. Choose **Send to a friend** and check the project.
2. Press **Export**. REngine writes the files, lets the finished game play itself once without a window, and packs everything into one ZIP file. This can take a few minutes. **Cancel the export** leaves nothing behind.
3. When you see **The game is ready**, press **Show in folder**.
4. Give the ZIP file to your friend, for example on a USB stick or through a cloud folder. Many mail services refuse a ZIP file with a program in it.

![The finished export with the size of the game and the button Show in folder](../images/export-ready.jpg)

REngine never overwrites a file. If the name is already taken, the new file gets a number behind its name.

The ZIP file contains the game, a folder `data` with everything it needs, a text `Read me.txt` with the first steps, and `Licenses.txt`.

## What your friend sees on Windows

1. Your friend clicks the ZIP file with the right mouse button and chooses “Extract All”. The game needs the files beside it, so it must not be started inside the ZIP file.
2. Your friend opens the new folder, and the folder inside it, until the program with the name of the game is there. A double-click starts it.
3. Windows may stop it with the message “Windows protected your PC”. A click on “More info” and then on “Run anyway” starts the game.

The message appears because the game has no paid signature, so Windows does not know who made it. It does not mean that Windows has found a virus. But it does not mean that everything is fine either. Your friend should go on only if the file really comes from you. Tell your friend about the message before you send the game.

The game runs on 64-bit Windows 10 and 11 with a graphics card for DirectX 12 or Vulkan. It installs nothing and needs no account and no internet. If your friend deletes the folder, the game is gone.

| Key | What it does |
|---|---|
| W A S D or the arrow keys | Move |
| Shift | Run |
| Space | Jump, if the player is a character |
| Left mouse button | Walk to this place |
| Right mouse button | Turn the camera |
| Mouse wheel | Come closer or go away |
| Esc | Menu |
| F11 | Full screen |

## Steam

REngine makes a folder for you, and you upload it yourself. You need an account for developers at Steamworks, and Steam asks for a fee for every game. Steam and Epic also want contracts and personal data. If you are under age, do this together with an adult.

1. Choose **Steam**. Enter the **App ID** and the **Depot ID** from your Steamworks pages and a **Version**, for example 1.0.0. Normally the two numbers are different.
2. Check the project and press **Export**. You get a folder with your game's name and `-Steam` at the end.

| In the folder | What it is for |
|---|---|
| `content` | The files the players get. Do not change them |
| `scripts` | Settings that the upload program reads |
| `output` | The upload program writes its reports here |
| `README - Steam.txt` | All steps with your own numbers and commands |

What you do yourself:

1. Download the Steamworks SDK, read its terms and decide whether you accept them. The upload program is in it.
2. Make a separate Steam account for uploads that has only the two rights “Edit App Metadata” and “Publish App Changes To Steam”.
3. Enter in Steamworks which program starts the game, add the depot to the packages and publish these settings.
4. Run the first command from the README. It only rehearses and uploads nothing. Then run the second one.
5. Put the uploaded game on a beta branch, install it from Steam and try it. Put it on “default” only after that.
6. Fill in the store page. Say in the “Content Survey” which parts were made with AI. Steam checks the page and the game before they are released.

## Epic Games Store

REngine makes a folder here too, and you upload it yourself. You need an account in the Epic Developer Portal.

1. Choose **Epic Games Store** and enter a **Version**. The four fields **Organization ID**, **Product ID**, **Artifact ID** and **Client ID** may stay empty for now.
2. Check the project and press **Export**. You get a folder with your game's name and `-Epic` at the end.

| In the folder | What it is for |
|---|---|
| `build` | The files the players get. Do not change them |
| `cloud` | The upload program keeps its own files here |
| `README - Epic.txt` | All steps with the command for the upload |

What you do yourself:

1. Download the BuildPatch Tool from Epic.
2. Look up the four IDs in the portal. The README says where each of them stands.
3. The portal also gives you a “client secret”. It is a password. Enter it only in the command window, as the README shows. REngine never asks for it. Do not give it to anybody.
4. Run the command from the README. Every version can be uploaded only once, so export the next one with a higher number.
5. Choose “Manage Platforms” in the portal and tick Windows. Install the game, try it and send it in for review.

## Let an AI look at the results

You do not need this. If you have connected an [AI account](ai.md), open **AI review (optional)** after the checks. **Read the text for the AI…** shows you the whole text. **Send once** sends only this text and the fixed rules of REngine to your AI account. **Do not send** sends nothing. The text contains no file, no key and no folder. The answer changes nothing in your project.

## What has not been tried yet

On the computer where REngine is made, an automatic player started an exported game from its unpacked ZIP file and won it. A test tool also played one in its real window with keys and clicks: winning, playing again, the pause menu, the full screen and quitting. Nobody has tried these things yet: a person who plays an exported game to the end, a second computer with a fresh Windows, the message of Windows with a file from the internet, and a real upload to Steam or Epic.
