# Skills

[Türkçe](skills.tr.md)

A skill is a text that tells the chat how to do one thing well, for example how to build a cozy camp. People write skills and give them to others. This guide shows how you add one, use it and write your own.

A skill cannot run programs, go online or see passwords. A change that comes from a skill is only a suggestion. It waits until you press **Apply**, like every other suggestion of the AI.

You can add and read skills without an account. To use them in the chat you need an [AI account](ai.md).

## Add a skill

1. Open your project. Drag the skill from the File Explorer onto the window of REngine. It can be a file with the name `SKILL.md`, a folder with this file in it, or a file that ends in `.zip` or `.skill`. Drop one skill at a time.
2. REngine shows you the skill. Nothing is installed yet. Read **What it may suggest** and, if it is there, **Worth a look**. **Full text** shows every word of it.
3. Press **Add skill**. If you do not like what you see, press **Cancel**.

![The preview of a skill with its author, what it may suggest and the button Add skill](../images/skill-preview.jpg)

You can also do it without dragging: open **Skills** in the chat, press **Add a skill…** and then **Choose file…** or **Choose folder…**.

**Worth a look** points out sentences about programs, web addresses, passwords or keys, hidden notes, and sentences that try to change the rules of the chat. Such a skill is not always bad. Read these sentences, and add the skill only if you trust the person who wrote it.

If the package contains programs, scripts or pictures, REngine lists them but does not install them.

## Use a skill in the chat

Write a slash, the name of the skill and your wish:

```text
/cozy-camp Build it next to the lake
```

- While you type the name, REngine shows the skills that begin like it. The Tab key completes the name.
- The skill also guides your next messages. Its name stands above the text field. A click on it takes the skill out of the chat.
- You can write without a slash too. If one of your skills fits your words, REngine shows its name with the words “may help with this message”. It is used only if you click it.
- A conversation uses one skill at a time.
- At each of your messages you see which skill and which version went along.

![The chat with the call of the skill, and a camp with a fire, seats and three trees as a preview](../images/skill-chat.jpg)

This camp comes from [the example of this guide](../examples/skill/SKILL.md). A small sample program on our own computer gave the answer, not a real AI.

## Switch off, update, go back, remove

Open **Skills** in the chat, press **Manage skills…** and click a skill.

- The switch next to the name says **On** or **Off**. A skill that is off is not offered in the chat.
- **What it may suggest** lists its permissions. You can switch off each of them.
- **Update** takes a newer version: **From a file…** or **From a folder…**. REngine shows **What changes** first, and you press **Update skill**. If the new one names another author, REngine asks **Replace the installed skill?** instead, because it may be a completely different skill with the same name.
- **Kept versions** holds up to 10 versions. **Go back…** also shows you the difference before anything happens.
- **Remove…** deletes the skill and its kept versions from this project. You cannot undo that. The file or folder you added stays where it is.

## Write your own skill

You need no program for it, only a text editor such as Notepad.

1. Make a folder with the name of your skill, for example `snow-day`.
2. Put a text file with the name `SKILL.md` into it.
3. Begin the file with a header between two lines of `---`. Below it write what the AI should do, in your own words.
4. Drag the folder onto REngine and look at the preview.

This is a complete skill. You can copy it:

```markdown
---
name: snow-day
description: Turns the scene into a winter day. White ground, snow on the trees and pale blue light.
allowed-tools: spawn_entity set_material set_lighting
metadata:
  version: "1.0"
  author: Your name
---

# Snow day

1. Give the ground the color 0.80, 0.85, 0.90.
2. Put a flat white cone on top of every tree.
3. Set the sun low and give it a pale blue color.

Say in one sentence what you changed.
```

A longer one is [the example of this guide](../examples/skill/SKILL.md). It builds a camp with a fire, seats and trees. On its page press “Download raw file”, then drag the file onto REngine. Its name must stay `SKILL.md`. If you choose the folder around it instead, REngine remarks that the folder and the skill have different names. That does no harm.

### The header

| Line | Needed | What belongs there |
|---|---|---|
| `name` | yes | The name for the chat, 1 to 64 characters: small letters from a to z, digits, and single hyphens between them |
| `description` | yes | What the skill does and when it helps, 1 to 1,024 characters. REngine compares your messages with it |
| `allowed-tools` | no | What the skill may suggest, with a space between the words |
| `version` below `metadata` | no | The number of your version, up to 32 characters |
| `author` below `metadata` | no | Your name, up to 60 characters. REngine cannot check it and writes “not verified” behind it |
| `license` | no | What others may do with your skill, up to 120 characters |
| `compatibility` | no | For which program you made it, up to 500 characters |

These words can stand at `allowed-tools`:

| Word | What it allows |
|---|---|
| `spawn_entity` | **Add objects** |
| `update_transform` | **Move, turn and scale objects** |
| `set_material` | **Change colors** |
| `set_lighting` | **Change the sun** |
| `delete_entity` | **Delete objects** |
| `meshy_generate` | **Request Meshy models · Uses credits** |
| `blender_model` | **Request Blender models · On this computer** |

If you name none of them, the skill gets the first four. Words for other programs do not matter: REngine lists them and gives nothing for them.

### Tips for the text

- Write short sentences and give numbers. One unit in the scene is one metre.
- The AI can add cubes, spheres, cylinders, cones and planes.
- One answer can hold up to 64 changes. An object with a color needs two of them.
- Say what the AI should do if there is no room or if something is missing.

## What is not allowed

A skill cannot take a name that REngine needs itself, such as `help`, `settings`, `scene`, `meshy` or `blender`. A name must not begin with `rengine-` either.

| What | At most |
|---|---|
| The file `SKILL.md` | 64 KB, its header 16 KB |
| Each further text file | 256 KB |
| All texts of a skill together | 1 MB |
| A `.zip` or `.skill` file | 16 MB, unpacked 64 MB |
| Files and folders in it | 512 of them |
| Skills in a project | 32 of them |

REngine installs only texts, such as `.md`, `.txt`, `.json`, `.csv` and `.yaml` files. The AI gets the further files only if your text in `SKILL.md` names them, and at most 96 KB go along with one message. Of the files that do not fit it only gets the names.

## Where your skills are

A skill belongs to one project on one computer. REngine keeps it in your Windows user folder and not in the project folder. So it does not get into an exported game or into a room, and a project folder from somebody else cannot bring a skill with it. On another computer you add it again.

Adding, updating, going back and removing were tried in the window of REngine. Automatic tests cover them too, and the example of this guide is one of them. A conversation with a skill and a real AI account has not been tried yet.
