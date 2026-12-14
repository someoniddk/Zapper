# Importing classic movies

Drop a movie ZIP on the window, press **Import**, or run
`zapper-cli import movie.zip movie.json`.

## What comes across

Scenes and their lengths, characters, expressions, actions, movement, props,
backgrounds, colours, bubbles, camera shots and pans, artwork effects, music,
sound effects, and spoken lines with their speakers.

## When something is wrong

One bad file does not stop an import. It is skipped and listed under **Import
notes**. Importing fails only when the file is not a ZIP or has no usable
`movie.xml`.

- Spoken lines keep their original length. A voice that runs long is sped up.
- A line is spoken by its original voice if that can still be heard. Its words
  are sent to the voice's website the first time the movie is played or exported.
  Switch this off in the settings, or with `--offline-voices`.
- A line without a speaker is read by a hidden narrator.
- A scene keeps one camera shot.
- Ready-made characters only show in a movie of their own theme.

Business Friendly is not included. Its assets can be added by people who have
their own copy.
