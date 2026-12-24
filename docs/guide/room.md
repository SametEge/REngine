# Build together in a room

[Türkçe](room.tr.md)

In a room several people work on the same project at the same time, and everybody sees what the others change. One computer holds the room. The others come in with a link. Nobody needs an account.

## What you need

- Everybody has the same version of REngine.
- The room runs on the computer of the person who opened it. REngine must stay open there.
- The computers are in the same network, for example in the same home. For friends somewhere else read [Friends in another network](#friends-in-another-network).

Nobody has tried a room with two real computers yet, neither in one home nor over the internet. So far two editors worked together on one computer, in automatic tests and in two real windows, also after a lost connection. Try a room with a copy of your project first.

## Open a room

1. Open your project and press **Room** at the top.
2. Write **Your name for the others**, for example Deniz.
3. Choose **Computers in my network** below **Who can reach the room?**. If you only want to look around in the window first, choose **Only this computer**. Then nobody else can come in.
4. Press **Open the room**.

Windows may ask once whether others can reach REngine. Allow it for private networks. REngine never changes the firewall by itself.

The room uses TCP port 47800. A port is a number that tells your computer which program a connection is for. If another program already uses it, REngine takes the next free one, up to 47807.

## Invite someone

1. In the window **Work together** open **Invite**.
2. Choose below **What can the new person do?**: **Can edit** or **Can only look around**.
3. Choose how long **The link works for**: **1 hour**, **1 day**, **1 week** or **30 days**. Next to it choose how many people it lets in, from 1 to 16.
4. Press **Create and copy link**. Now the link is in the clipboard. Paste it into a message to your friend with Ctrl+V.

![The part Invite with the role, the time the link works and the button Create and copy link](../images/room-invite.jpg)

The link is like a password: whoever has it can come in. Send it only to the people you invite. REngine never shows it on the screen, so nobody can read it over your shoulder. Below **Links that still work** you can take a link back with **Withdraw**.

## Join a room

1. Copy the link you received. It begins with `rengine://join/`. A click on it does nothing, so copy it.
2. Press **Join a room** on the start page, or **Room** at the top and then **Join a room**.
3. Paste the link into **Invitation link**, write your name and press **Join**.

REngine copies the project to your computer and opens it when everything is there. This copy stays on your computer when you leave the room.

## Friends in another network

REngine has no server on the internet, so your friend must reach your computer directly. There are two ways. Both change something in your network, so ask an adult or somebody who knows it.

- Port forwarding: The router is the box that connects your home to the internet. In its settings somebody enters that TCP port 47800 leads to your computer. The link then needs your public address, the one under which the internet sees your home.
- A private network, called VPN: A separate program connects your computers as if they were in the same home. All of you use the same one. The link then needs the address of your computer in this private network.

Enter this address before you open the room: open **Friends in another network, port** and write it into **Address for these friends (optional)**. The **Port** stands there too. If a room is already open, close it and open it again with the address.

Some internet providers give you no public address of your own. Then only the private network works.

A forwarded port lets the whole internet knock at REngine. Only a person with a link gets in, but take the forwarding back when you no longer need it.

## Work at the same time

The card **In the room** lists everybody. In the scene you see where the others look and what they have selected. Click a person in the card to go there, or follow the view of this person. Moving your own camera ends that.

![Two people in one scene, with the card In the room and the name at the selected object](../images/room-together.jpg)

### Who may do what

| Role | What this person can do |
|---|---|
| **Owner** | Edit, invite people, change their role and remove them |
| **Can edit** | Change the project |
| **Can only look around** | See everything and change nothing |

The owner finds the others in the window **Work together** under **People** and can change a role there at any time. **Remove** ends the connection of a person at once, and the link of this person stops working. The copy on that computer stays.

### Two people and one object

- While you drag an object, nobody else can change it. REngine tells the others that you are moving it.
- You change different things in the same moment, for example you the name and your friend the color: Both changes stay.
- You change the same thing in the same moment, for example both of you the color: The change that reached the room first stays. The other one gets a card and decides with **Use mine** or **Keep theirs**.
- Ctrl+Z takes back only your own changes, never those of the others.

## What the others see, and what they never see

The others see your name, where you look, what you select, what you are doing, for example moving something or testing the game, and which object you are asking the AI about. They get the scenes of the project and its models, pictures and sounds.

A suggestion of your AI appears in the scene of the others before you approve it. Switch off **Show my proposals in the scene before I approve them** if you do not want that. With **People who only look around see proposals too** the owner decides whether these people see suggestions as well.

The others never get your chat, your AI accounts, your keys, your credits or your [skills](skills.md). The connection between the computers is encrypted, so nobody can read along on the way.

## When the connection breaks

- REngine shows **Offline** at the top and tries again and again by itself, with at most 12 seconds between two tries. **Try now** does it at once. If the other side just falls silent, REngine notices it after 16 seconds.
- You can go on working. Up to 512 changes wait and go out when the room is back.
- If somebody changed the same thing meanwhile, you get the card with **Use mine** and **Keep theirs**.
- If you leave the room before the connection is back, the waiting changes stay only in your copy.

## Leave, close and come back

- A guest presses **Leave the room**. The own copy is saved and stays.
- The owner presses **Close the room**. All others lose the connection and keep their copy. The same happens when the owner closes REngine.
- **Your rooms** lists the rooms you were in. The owner uses **Open again**, a guest **Return**. **Forget** deletes the key of the room from this computer. The project stays.
- If another program uses the port of the room when the owner opens it again, the room gets a new port. REngine tells the owner. Then old links do not work any more, and everybody needs a new invitation.

## Limits

| What | At most |
|---|---|
| People in the room at the same time, with the owner | 16 |
| People who can come back to the room | 64 |
| Invitations that work at the same time | 32 |
| Objects in the project | 50,000 |
| The file `scene.json` of the project | 15 MB |
| One file | 64 MB |
| All files of the room together | 512 MB and 128 files |

If there is no place left, remove people who no longer take part. One invitation can let in several people. If you make one invitation too many, the oldest one ends.
