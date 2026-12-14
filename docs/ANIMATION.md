# Animation rules

These come from the original player's code and were compared with recordings of
three classic movies.

## Time

- 24 frames a second. Movie files count frames from 1.
- Movement is linear between points. Three or more points make a smooth curve.
- Every clip inside a character steps together, one frame per tick.

## Characters

- An action loops unless its artwork stops itself; then it holds its last frame.
- If the next scene has the same character in the same place, facing the same
  way, with the same action, the action carries on instead of restarting.
- Ready-made characters have a separate drawing for each facing. Exactly one is
  shown. A chosen head replaces the default head.
- **Look at the camera** (the eye button) uses the eyes drawn for that.
- Sizes and angles set for eyes, eyebrows and glasses replace the drawn ones.
- Colours that a design does not set stay as the artist drew them.
- In the newer themes an action is a moving skeleton with places for clothes,
  hands and shoes. Each place is filled with a drawing from that item's file.
- While speaking, the expression stays and only the mouth changes:

| Mouth | Talking mouth |
| --- | --- |
| happy, laugh, surprised, chewing, scheming | `talk_happy` |
| sad, cry, shock, sick | `talk_sad` |
| angry, taunt | `talk_angry` |
| anything else | `talk` |

The talking mouth has 100 drawings, from closed to wide open. Every second frame
the loudness of the voice chooses one, for recordings and text to speech alike.

## Backgrounds

- A furnished background is taken apart: its furniture becomes props that leave
  with it.
- The drawings inside a backdrop can be moved too. They keep their place in the
  pile. Anything as large as the stage counts as the backdrop itself.

## Props and effects

- Animation starts when the object appears.
- Fades, closing doors and similar clips play once and hold.

## Effects that were rules, not artwork

Zapper follows the numbers in the original player (`zapper-render/src/effects.rs`):

- Earthquake: the scene is drawn 5% larger and jolts every frame, then settles
  on the last frame.
- Hovering and Bumpy ride: the scene drifts along a fixed path.
- Upside down, Grayscale, Sepia, Double red alert: the whole picture changes.
- Fade in and Fade out: black, over the length of the effect.
- Firework and Fire spring: particles.

Where the original used random numbers, Zapper uses a fixed sequence, so the
preview and the exported video are the same.

## Editing

- Movements snap to 3 frames. The shortest scene is 6 frames.
- **Add scene** starts with everybody where the last scene left them.

## Known differences

- Only some original voices can still be heard (see `ARCHITECTURE.md`). The others
  are spoken by `espeak-ng`.
