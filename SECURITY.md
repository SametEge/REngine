# Security

## Which version gets corrections

Corrections go into the newest version. Older versions get none, so please update before you report a problem.

## Report a problem

Please do not write the details of a security problem into a public issue, a pull request or a discussion.

1. Open the page of this repository on GitHub and choose **Security**.
2. If you see the button **Report a vulnerability**, use it. Only you and the people who look after REngine can read this report.
3. If the button is not there, private reports are switched off at the moment. Then open a blank issue with the title "Security contact". Write only that you found a security problem and which part it is about, for example "rooms" or "Setup". Leave out how it works. A person who looks after REngine can then switch private reports on, or invite you to a private draft on GitHub.

A report helps most with these points:

- the version of REngine, which stands at the bottom left of the start page, and the version of Windows
- what somebody has to do, step by step
- what they could read, change or start with it
- a small example, if you have one

Use a test project and test accounts. Never send a real key, an invitation link, a chat or somebody else's project. If one of your own keys may have leaked, first make it invalid at the service that gave it to you.

There is no promised time for an answer and no reward. Please give us the chance to publish a correction before you write about the problem in public.

## What counts

These are examples of problems that we want to know about:

- A project, a model, a picture, a sound, a skill or a ZIP file runs a program, or reads or writes outside of its place.
- An AI answer, a skill or a coding agent changes a project without **Apply**, or gets more than the person allowed.
- Somebody enters a room without a valid invitation, gets more rights than their role has, or can read the connection.
- A key, a chat or a private folder ends up in a project, a room, an exported game or a message.
- The Setup or an exported game starts a file that does not belong to it.

## What REngine cannot protect

- A program that already runs under your Windows account can read your REngine folder. It holds your conversations, the links to rooms and the key of the open editor. Your API keys are in the Windows Credential Manager and not in this folder.
- A coding agent keeps the rights that it has on your computer. REngine only limits what the agent can do through REngine.
- Blender runs as a normal program on your computer, without a sandbox.
- Whoever has an invitation link can enter your room until the link runs out, is used up or is withdrawn. Send it only to the person who is meant to join, and withdraw links that you do not need any more.
- Whoever runs a room can read everything in it, and everybody in a room can keep a copy of the project.
- The Setup has no digital signature yet. Take it only from the releases of this repository, and [check the file](README.md#check-the-download).

[Limits of trust](docs/ARCHITECTURE.md#limits-of-trust) shows what REngine checks, and what leaves your computer and when.
