# AI in REngine

[Türkçe](ai.tr.md)

You can build and share a whole game without any AI. The AI is a helper that you may add. It looks at your scene and suggests changes, and you decide whether they happen. This guide shows what works without an account, what an account is for and what leaves your computer.

## What works without an account

Without any account you can

- build a scene, play it and save it,
- import models, pictures and sounds,
- [export your game](export.md) and open a [room](room.md) with friends,
- read and install [skills](skills.md),
- make or simplify a 3D model with Blender, if Blender is on your computer,
- give the chat simple orders for a file.

The last point works like this: Press **+ File** in the chat and choose a model or a picture. Write “place it”, “shrink it” or “apply texture” and press **Preview**. REngine understands these few orders by itself and sends nothing.

## What an account is for

With an account you can write to the chat in your own words. You ask a question about your scene, or you ask for a change such as “Put three trees behind the house”. An AI service on the internet reads your message and answers. That is why you need an account or a key from such a service, and the service may charge you for it. REngine itself has no accounts and sells nothing.

A key, also called an API key, is a long secret text from the website of the service. It works like a password.

| Name in REngine | What you need | Who reads your messages |
|---|---|---|
| ChatGPT (Codex) | A ChatGPT account and the Codex program on this computer | OpenAI |
| OpenRouter | An OpenRouter account. You sign in with your browser | OpenRouter and the company behind the model you choose |
| OpenAI | A key from OpenAI | OpenAI |
| Anthropic | A key from the Claude Console. A Claude.ai subscription does not work here | Anthropic |
| Gemini | A key from Google | Google |
| Ollama | The Ollama program on your own computer. No key | The Ollama program on your computer |
| OpenAI-compatible | The address of another program or service that speaks the same language as OpenAI | Whoever runs this address. It can be your own computer |

### Connect an account

1. Press **AI Account** at the top. The window **Accounts & tools** opens.
2. For ChatGPT or OpenRouter press **Sign in with ChatGPT** or **Sign in with OpenRouter**. Your browser opens, and you sign in there.
3. For a key look below **API key or local server**. Press **Claude · API key**. For all others press **More providers** and choose the name in the list. Paste the key into the field **API key**. Press **Load models** and choose a model, or type its name into **Model ID**.
4. Press **Test & save**. The test only looks whether the key and the model work. It sends no message.

![The window Accounts & tools with two buttons to sign in and a part for a key below them](../images/ai-account.jpg)

You can add more accounts under **Add profile**. To remove one, open **Usage & accounts** and the menu of the account. The entry is called **Sign out and remove profile** or **Delete saved profile and key**.

## Where your key is kept

REngine gives your keys and sign-ins to the credential store of Windows. That is where Windows keeps the passwords of programs. A key is never written into your project or into an exported game. If Windows does not accept it, REngine does not save it anywhere else.

Never type a key or a password into the chat.

When you delete an account in REngine, the key still exists at the service. If you do not need it any more, delete it on the website of the service too.

## What is sent, and to whom

A message goes out only when you press **Send** or the Enter key. Before the first message about a project REngine asks **Share project context?** and lists what will be sent. **Allow and send** is your permission for this project and this service. It ends at the latest when you close REngine. You can take it back earlier: click the gear at the top right, open **Skills & tools** and press **Revoke now**.

With a message the AI service receives

- your message, up to 4,096 characters, and what you and this service wrote before in the same conversation, or a short summary of it,
- your scene, if it is attached: the sun and up to 128 objects with name, shape, place, size and color,
- the selected object and up to 8 things that you pinned,
- the text of the skill in use, and the names and short descriptions of your other skills,
- whether Meshy and Blender are ready,
- the fixed rules that REngine gives to every AI.

It does not receive your model, picture and sound files, the folder names of your computer, or anything you wrote with another service. REngine also asks a service for the list of its models and for the rest of your quota. For that it sends nothing about your project.

You decide what is attached. The button “+ Scene” in the chat opens **Attach to chat**. There you switch **Scene · lighting and up to 128 objects** and **Follow the current selection** on or off, and you can pin objects.

| When | Who receives something | What |
|---|---|---|
| You press **Send** | The AI service of the account in use | The list above |
| You order a model from Meshy | Meshy | Your description of the model |
| You use Blender | Nobody | Blender works on your computer |
| You connect an AI program | The company behind this program | What the program reads in your project |
| You are in a room | The people in the room | The project, but [never your chat or your keys](room.md#what-the-others-see-and-what-they-never-see) |

REngine saves your conversations on this computer, outside the project folder. If you give the folder to somebody, your conversations are not in it.

## Change a scene with the AI

1. Write what you want and press **Send**. Shift + Enter begins a new line. **Stop** ends an answer that takes too long.
2. If the answer contains changes, the scene shows them as a preview. One answer can hold up to 64 changes. **View diff** lists them.
3. Press **Apply** to keep them or **Discard** to drop them. Until then your project stays as it was.
4. You do not like it after all? Press Ctrl+Z.

![The chat with a wish and its answer, four lanterns in the scene as a preview, and the buttons Apply and Discard](../images/ai-chat.jpg)

In this picture a small sample program on our own computer plays the part of the AI.

An AI can be wrong or misunderstand you. Look at the preview before you apply it. If you want only answers and no suggestions, switch off **Allow AI to propose tool actions** in the settings under **Skills & tools**.

## 3D models from Meshy and Blender

Meshy is a service on the internet that makes 3D models from a description. Press **AI Account**, open **Meshy**, press **Connect Meshy** and sign in on its website. You need no key. Making a model and giving it textures costs Meshy credits, and a download can count toward your plan. REngine asks you before each of these steps.

Blender is a 3D program. REngine starts it on your own computer to make simple shapes or to simplify a model. This needs no account, only Blender 4.2 or newer. Open the tab **Blender** in the same window and press **Check installation**. A file that is open in Blender stays as it is.

## Use Claude Code, Codex, Cursor or Antigravity

These four are programs of their own. You install them from their websites and sign in there. REngine can let them work with your open project: the program looks at the scene and prepares changes, and you approve them in REngine. For this REngine needs no account and no key. What the program reads goes to the company behind it, under your account there.

1. Open your project. Click the gear at the top right, open **Accounts** and press **Connect skill** at **AI programs**. Later this button is called **Manage AI programs**.
2. Press **Connect** next to your program. REngine puts a skill and an entry named “rengine” into the project folder. It makes a backup first and leaves all your other settings alone. The switch **Access for AI programs** goes on by itself.
3. Start the program in the project folder. The parts below tell you how.
4. Write your wish into the chat of the program. **Copy request** gives you an example.
5. The change appears in REngine as a preview. Press **Apply** or **Discard** there.

![The window AI programs with the switch for the access, the found programs and the button Connect](../images/ai-programs.jpg)

This is what a suggestion from such a program looks like. The name of the program stands beside the buttons. We took the picture with a small sample program that uses the name Claude Code.

![A suggestion with the name Claude Code: four lanterns beside the path of the small game, and the buttons Apply and Discard](../images/ai-proposal.jpg)

The connection works only on this computer. Nobody can use it from another computer, and Windows does not ask about a firewall for it.

### What a program may do

**Permissions in this project** has four switches. After **Connect** all of them are on.

| Switch | What the program can do |
|---|---|
| **May work in this project** | Read the scene, its objects and the list of files |
| **Suggest changes** | Prepare up to 64 changes at once as a preview |
| **Start and test the game** | Start and stop Play and steer the player |
| **Check the export** | Look for problems before an [export](export.md) |

REngine gives the program no command line, no other files, no passwords and no internet. But such a program can do more on its own, for example change files on your computer. You set that in the program, not in REngine.

A program can bring a model, a picture or a sound into your project only from the folder `incoming` inside the project folder. **Recent requests** shows you what the programs did last.

### Claude Code

- What REngine writes: `.mcp.json` and `.claude/skills/rengine/SKILL.md`.
- How you start: Press **Copy command**, open a terminal (a window for typed commands) and paste the command there.
- What you confirm: Claude Code asks once whether it may use the server “rengine”. Allow it. If you type `/mcp`, you see the connection.
- What was tried: Claude Code 2.1.357 connected by itself and found the skill and all 13 tools of REngine.

### Codex

- What REngine writes: `.codex/config.toml` and `.agents/skills/rengine/SKILL.md`.
- How you start: Press **Copy command**, open a terminal and paste the command there.
- What you confirm: Codex asks whether you trust the folder. Until you agree, it does not see REngine. If you type `/mcp`, you see the connection.
- What was tried: Codex 0.174.0 connected by itself, read a scene, prepared a change, and the change was applied and taken back. A small test program stood in for the editor.

### Cursor

- What REngine writes: `.cursor/mcp.json` and `.agents/skills/rengine/SKILL.md`.
- How you start: Open the project folder in Cursor. **Copy command** gives you a command for it.
- What you confirm: Open “Customize” in the sidebar of Cursor, find “rengine” and switch it on.
- What was tried: With Cursor 3.32.25 the files were written correctly, and the entry works when it is started directly. Nobody has seen yet that Cursor itself connects.

### Antigravity

- What REngine writes: `.agents/mcp_config.json` and `.agents/skills/rengine/SKILL.md`.
- How you start: Press **Copy path** and open this folder in Antigravity.
- What you confirm: Antigravity asks whether you trust the folder. Agree, then look under “Plugins › Installed › MCP Servers”. In the Antigravity editor it is “… › MCP Servers”.
- What was tried: Antigravity 2.42.0.0 found the skill, but it did not show the connection, not even after the folder was trusted. The entry works when it is started directly.

### Disconnect a program

Open the window **AI programs** again. Press **Remove…** next to the program and then **Remove**. The skill and the entry “rengine” disappear from the project folder. Your own settings and your scene stay. Codex, Cursor and Antigravity share one skill folder. It goes when you remove the last of the three.

If you only want a break, switch off **Access for AI programs**. Then no program can reach this editor.

### When a program does not connect

- **Set up · Not connected**: Start the program in the project folder, or begin a new conversation there. Confirm what it asks. The switch **Access for AI programs** must be on.
- **Needs a repair**: A part of the setup is missing or was changed. Press **Repair**. Your own settings stay.
- **Set up · Not allowed**: The files came with the project, for example from a friend. Press **Allow** only if you want this program to work here.
- You started REngine as administrator: Close it and start it normally. Otherwise the program cannot reach it.

## What has not been tried yet

This version has not been tried with a real account of an AI service or of Meshy yet. Nobody has had a real conversation in one of the four programs either. The automatic tests use stand-ins for these services.
