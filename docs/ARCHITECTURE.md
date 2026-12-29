# How Zapper fits together

| Crate | Job |
| --- | --- |
| `zapper-core` | The project format and timing rules. No drawing, no files. |
| `zapper-assets` | Finds classic assets, reads theme lists, converts SWF artwork to shapes, imports classic movies. |
| `zapper-render` | Draws a project at any time and size. The preview, thumbnails and exports all use it, so they match. |
| `zapper-audio` | Mixes music, effects and speech into one track, and measures how far mouths open. Playback uses `ffplay`. |
| `zapper-export` | Feeds frames and sound to FFmpeg. |
| `zapper-app` | The editor and character creator. |
| `zapper-cli` | The same features from a terminal. Run `zapper-cli help`. |

SWF files are only ever read as data. Nothing runs ActionScript.

Programs needed at run time: `ffmpeg`, `ffplay`, `espeak-ng`, and `curl` for the
original voices. Recording a voice
also needs `pw-record`, `parecord` or `arecord` on Linux; on Windows `ffmpeg` records, from the
first microphone or the one with `ZAPPER_MIC` in its name.

## Where the editor's parts are

| File in `zapper-app/src` | Part |
| --- | --- |
| `app.rs` | What is open and selected, and what can be done to it |
| `tray.rs` | Top bar and the tray of things to add |
| `panel.rs`, `voice.rs` | Settings of the selection; voices |
| `stage_ui.rs` | Stage: handles, movement arrows, camera frames |
| `timeline.rs` | Scenes, objects, voices, sounds: moving, cropping, stretching |
| `snap.rs` | Lining up objects while they are dragged |
| `dialogs.rs` | Preview, open, export, settings, help |
| `creator.rs`, `creator_panels.rs`, `creator_stage.rs`, `library.rs` | Character creator; dragging its parts; My characters |
| `edit.rs` | Changes to a scene, without any interface |

## Voices

The original voices come from the public demo pages of ReadLoud (Ivona), CereProc
and Nuance. `zapper-assets/src/online_voices.rs` lists them and
`zapper-audio/src/online.rs` asks for them. No account or key is used. The words
of a line are sent once, and the answer is kept in `speech`. If a page does not
answer, `espeak-ng` speaks and the page is left alone for a minute.

Amazon's voices (Polly) are free through NextUp's public demo (`fetch_nextup`): the
demo hands back a short-lived signed address at Amazon and the sound is fetched from
there. A user who adds their own AWS account gets Amazon's neural voices instead.

Acapela Cloud, Vocalware and iSpeech, and Amazon Polly for a user who connects it, are
asked through their documented interfaces, with the user's own account (Settings). The keys are in
`voice-accounts.json` in the data folder, readable by the user only, and reach `curl`
through its input so that they never show in the list of running programs. Do not add
keys or sign-ins that belong to somebody else, such as the ones found in other
programs. iSpeech's demo key is of no use: it adds an announcement to every line.

Cepstral's demo page answers with links to sounds that do not exist, so its voices come
from its own program: `swift`, in `SWIFT_HOME`, `/opt/swift` (`Cepstral` in the program
folder on Windows) or on the `PATH`, with a `voices` folder there or next to its `bin`.

Not used: VoiceForge (its terms give paid users downloads, but there is no interface for
other programs), and the ways into TikTok and Streamlabs that need somebody else's
account or a faked sender.

These pages can change or close at any time. To see which voices still work:
`cargo run -p zapper-audio --example voices -- readloud`.

## Fonts

`zapper-assets/src/fonts.rs` finds fonts in three places: `go/font` in Wrapper: Offline
(`ZAPPER_FONTS` can name another folder), the computer's own font folders, and `fonts` in
Zapper's data folder, where files the user opens are copied. A classic font is an SWF file and
is rebuilt as TrueType data when it is needed, so everything else only sees normal font files.
A bubble keeps where its font is from and its name, such as `classic:Lato`. If that font is
missing, the built-in Droid Sans Bold is drawn instead.

## Where files live

- Assets: the first Wrapper: Offline store that is found, or `ZAPPER_ASSETS`.
- Projects, settings and imported movies: `~/.local/share/zapper`.
- **My characters**: one file each in `~/.local/share/zapper/characters`. Every
  video can use them. A video also keeps its own copy of the characters in it,
  so deleting one from the library never breaks a video.
- Lines spoken by original voices: `speech` in that folder.
- Keys of voice accounts: `voice-accounts.json` in that folder.
- Recorded and uploaded voices and sounds: `voices` and `sounds` in that folder.

An imported movie keeps its own files in `imports/`. The saved project points
there, so keep that folder.

## Keeping the editor quick

- Importing, sound mixing, thumbnails and exporting run on their own threads.
- Large pictures are drawn in strips on all processor cores, and furniture that
  stands still is drawn once.
- Moving backgrounds run on at 12 frames a second while a scene is edited. They
  stop when the window is in the back or untouched for a minute.
- Otherwise the stage is redrawn only when the 24 fps frame or the project changes.
- Asset lists only touch what is on screen.

## Keeping it easy on the eyes

Colours live in `zapper-app/src/theme.rs`. The dark look is fixed and does not
follow the desktop theme. Put cut-out artwork on `theme::BACKDROP`, never white.

## Tests

`cargo test --workspace`. The editor tests in `app_tests.rs` use simulated mouse
and keyboard input. Tests that need classic assets pass silently without them.

`monkey` clicks around at random to find crashes. It is skipped by default; see
the comment above it in `app_tests.rs` for how to run it safely.

## Icon

`assets/linux/install.sh` adds Zapper to the application menu. Wayland desktops
only show a window's own icon after that.

On Windows `assets/windows/install.bat` adds it to the Start menu, with `zapper.ico`, which
is made from `assets/brand/zapper-icon.png`. `Zapper.bat` sets `HOME` for Zapper and starts it.
