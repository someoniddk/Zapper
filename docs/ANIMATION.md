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
- Changing the length of a scene or an object never changes the speed of anything.
  What lasted until the end of the scene still does, walking off and fading out stay
  at the end, and everything else keeps its time. Somebody who has arrived stands
  still instead of walking on the spot.
- A scene grows when a line, a sound effect or an effect is added that ends later.
  Music does not count. It does not get shorter than what is in it, unless **Shift**
  is held while its end is dragged.
- An effect that is seen once, such as an explosion, lasts as long as its artwork.
- Only the speed field of an action or a prop makes it play slower or faster.
- Objects snap to the edges and middles of others, to the screen and to equal gaps,
  within 6 points on the screen. **Ctrl** moves freely.
- A prop in the hand follows the hand spot of the action, at the size and angle the
  artwork gives it. Actions without such a spot do not show it.
- A new video starts with one scene of 60 frames (2.5 seconds), like the original
  (`SCENE_FRAME_DEFAULT`). Added scenes are as long.
- **Add scene** starts with everybody where the last scene left them.

## Headgear

- A character wears at most one prop marked `wearable` in its theme; a new one
  replaces the old. Dropping one from the tray on a character puts it on; the
  Headgear menu under the actions does the same and takes it off.
- The rules are those of the original player (`setWearForCharObj`) and Studio
  (`AssetViewHeadWearController`): the prop goes into the head's container, after
  the face and hair, so it turns with the head. It keeps one size however large
  the head or body is drawn: `scale = 1 / |scale of the head in the character|`.
  Inside it, the part named `theTop` gets `y` = the top of the head
  (`defaultHead.getBounds(head).y`, or of the expression that replaces it). A
  `theBottom` part stays where it is drawn, at the neck.
- Because that top is measured in the head's own units, a character whose head
  is drawn much smaller than its file (Cliff in Street, at 0.31) gets the hat
  well above the head, as in the original. Items made for a theme fit its
  characters: Willie's cowboy hat, Akon's shades, Domo's chef hat.
- Old movies keep a worn prop as `<wear><file>…</file></wear>` inside `<char>`.
- Things worn or held come from any theme. What a character has is named the way
  its own theme names it: its theme's files plainly, others as `theme.file`.
  Items are made for their own theme's heads, so a Comedy World hat is big on an
  Anime character, as it would be in the original.

## Mixing themes

- The theme menu at the top chooses what the tray shows; the video keeps its
  theme, which only decides what a new video starts with. "New video" uses the
  theme shown. This is how the original Studio's theme selector worked
  (`ThumbTray.switchTheme`).
- Backgrounds, props, sounds and effects of another theme are named
  `theme.file` in the video, like the original's movie files did; the ones a
  theme shares from `common` are named `common.file`. Scripted effects are code
  and have no theme.
- A character keeps its theme (`Character.theme_id`) and is drawn with that
  theme's actions, expressions and art, and offered its actions in the panel.
  One whose theme is missing, or does not know it, is looked for in the video's
  theme, as before. Old movies with ready-made characters of other themes now
  show them.

## Enter and exit effects

- Characters, props and bubbles can have an enter and an exit effect, as in the
  original's ENTER/EXIT panel (`AssetTransition`). The kinds are the classic
  Flash transitions (`fl.transitions`) the original used for characters and
  props: Fade, Wipe (from a side), Iris (a square), Iris circle, Blinds (10
  strips), Pixel dissolve (10 by 10 squares), Blur and Photo (a flash).
- An effect lasts a second by default (the original's 24 frames). The enter
  effect starts when the thing appears; the exit effect ends when it goes. If
  both would run at once, the one showing less counts.
- The effect applies to the whole thing as drawn, inside the box around it.
- While a scene is edited everything is seen whole, so it can be picked; the
  effects play in playback, the preview and the video.
- Somebody carried into a continued scene is already there: the copy has no
  effects.
- Not here: the hand-drawn and hand-slide effects, which need the original's
  hand artwork, the Business-theme text effects, and transitions between scenes.

## Keyframes and layers

- A movement is a list of keyframes: where the object is, how large, its angle, its
  direction and how see-through it is. Between two keys it goes *steadily* (the
  classic way and the default), *smoothly* (slow start and end), *speeding up*,
  *slowing down*, or it *jumps* at the next key. The choice belongs to the key it
  leaves. Old projects and imported movies have only steady, fully visible keys.
- Keyframes of a character count from when it appears; those of a prop from the
  start of the scene. They stay at least a frame apart and inside the scene.
- **K** stores the selected character or prop as it is at the playhead. An object
  that did not move yet also gets a key at the start (or, for a key at the very
  start, at the end), so there is always something to move from.
- With the playhead on a key in the middle, dragging, resizing, turning or flipping
  changes that key only. On the first or last key the path bends along, as enter and
  exit motions always did; between keys the whole path moves.
- Removing keys down to one stops the movement where that key was.
- The Layers window lists the scene front to back. Dragging a row renumbers all
  layers from the back. "Shown in the video" is the same setting as *Hidden* in the
  side panel. A locked object cannot be picked or dragged on the stage; it can still
  be chosen in the Layers window or on the timeline and changed in the side panel.

## Known differences

- Only some original voices can still be heard (see `ARCHITECTURE.md`). The others
  are spoken by `espeak-ng`.
