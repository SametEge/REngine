---
name: cozy-camp
description: Builds a small cozy camp in the scene. A campfire in the middle, seats around it, a few trees behind them and warm evening light.
license: MIT OR Apache-2.0
compatibility: Made for the chat of REngine.
metadata:
  version: "1.0"
  author: REngine examples
allowed-tools: spawn_entity update_transform set_material set_lighting
---

# Cozy camp

Build a small camp that looks inviting from every side: a fire in the middle, seats around it, three trees behind the seats and the light of a low sun.

## Before you build

1. Look at the scene in the message. Note how high the ground is and what already stands there.
2. Build where the author says. Without a place in the request, use a free spot near the middle of the scene.
3. The camp needs a free circle 9 metres wide. Keep it away from the player, the coins and the finish, and leave a way of 2 metres around it.
4. If no scene came with the message or there is no room, ask one short question.

## Measures

- One unit is one metre. Y points up.
- A new shape is 1 metre wide, high and deep, and its position is its middle. Something that is H metres high stands on the ground at Y = ground + H / 2.
- One answer holds 64 changes at most. Every part below needs two: one to add it and one for its color. With the sun, the whole camp takes 43.
- Colors are linear RGB values from 0 to 1.

## Parts

"Middle" is the place of the fire. The clearing is 0.06 metres high, so everything on it stands 0.06 metres higher than the ground.

| Part | How many | Shape | Size X, Y, Z | Where | Color |
|---|---|---|---|---|---|
| Clearing | 1 | cylinder | 9, 0.06, 9 | middle | 0.20, 0.12, 0.05 |
| Stone | 6 | sphere | 0.35, 0.25, 0.35 | 0.7 from the middle, one every 60 degrees | 0.22, 0.22, 0.24 |
| Firewood | 3 | cylinder | 0.14, 0.9, 0.14 | middle, lying, see below | 0.16, 0.07, 0.03 |
| Flame | 1 | cone | 0.5, 0.9, 0.5 | middle | 1.0, 0.32, 0.03 |
| Seat | 4 | cylinder | 0.55, 0.45, 0.55 | 2 from the middle, one every 90 degrees | 0.18, 0.08, 0.03 |
| Tree trunk | 3 | cylinder | 0.35, 1.6, 0.35 | 3.8 from the middle on one side, 35 degrees apart | 0.14, 0.06, 0.03 |
| Tree crown | 3 | cone | 2.2, 3, 2.2 | above its trunk, middle 2.8 above the clearing | 0.04, 0.16, 0.06 |

Three rotations let the firewood lie on the clearing and cross in the middle. Copy all six decimals, the editor refuses a rotation that is rounded more:

- 0, 0, 0.707107, 0.707107
- 0.353553, 0.353553, 0.612372, 0.612372
- 0.612372, 0.612372, 0.353553, 0.353553

Give every part a clear name, for example "Camp stone 1" or "Camp seat 2".

## Light

Move the sun low and make it warm: direction 275 degrees, height 14 degrees, 9000 lux, color 1.0, 0.58, 0.30. Leave the sun alone if the author wants a certain time of day.

## Other camps

- Winter: clearing 0.75, 0.80, 0.86 and crowns 0.55, 0.65, 0.68. A pale sun with the color 0.85, 0.92, 1.0.
- Beach: clearing 0.62, 0.48, 0.27 and no trees. Two more seats instead.
- Large: 6 seats at 2.6 metres. The camp then takes 47 changes.

## Your answer

Say in two short sentences what the preview shows and what the author could try next, for example more seats or a winter camp. Write in the language of the author.
