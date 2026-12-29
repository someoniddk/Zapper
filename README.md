<p align="center">
  <img src="assets/brand/zapper-logo.png" alt="Zapper" width="360">
</p>

<p align="center">
  The classic GoAnimate video maker and character creator, rewritten in Rust.<br>
  No Flash. No blinding white screen. No endless loading.
</p>

![The video editor with a Comedy World character selected](docs/images/editor.png)

> [!IMPORTANT]
> **AI notice:** Zapper is made mostly with AI tools. They wrote most of the code,
> the tests and the documentation, this page included. The ideas, direction and
> feedback come from a person. If AI-made software is not for you, that is fine,
> but this project will keep relying on it.

## What is Zapper?

Zapper is a fan project that brings back the GoAnimate Legacy Video Maker, in the
spirit of [Wrapper: Offline](https://github.com/wrapper-offline/wrapper-offline).
It uses the original artwork, but everything that runs is new: the animation
engine, the editor and the character creator. SWF files are only read as data, and
no Flash Player, ActionScript or Ruffle is involved.

The goal is to keep what made GoAnimate fun and make it fast, smooth and easy on
the eyes.

## What it can do

**Video editor**
- The classic layout: tray on the left, stage in the middle, timeline below
- Scenes, movement paths, enter and exit slides, camera shots, effects and speech bubbles
- The classic GoAnimate fonts for bubbles, with bold where a font has it, or any
  installed font or TTF, OTF or WOFF file. The list shows each font in itself
- Enter and exit effects from the original: fade, wipe, iris, blinds, pixel
  dissolve, blur and photo flash
- Videos that mix themes: choose another theme in the menu at the top and its
  characters, props, backgrounds and sounds join the same video
- Keyframes for characters and props: move, grow, turn, flip and fade at chosen
  moments, steadily, smoothly, speeding up, slowing down or with a jump
- A Layers window to see what is in front, drag things in front of each other,
  hide them from the video or lock them against the mouse
- Backgrounds that move while you edit, with furniture you can drag around
- Objects that snap into line with each other and with the screen, with guides
- A timeline where every bar can be moved, made longer or cropped. Nothing plays
  slower or faster because of it, and scenes grow to fit their sounds and effects
- A speed for each animation, if you want one
- Props a character can hold in their hand, and hats, glasses and masks they can
  wear on their head
- Actions you can try on the stage by pointing at them
- Characters that look into the camera with one click
- Export to MP4

**Character creator**
- The classic layout: round category buttons and a grid with the parts themselves
- Drag, resize and turn eyes, hair, mouths, glasses or the whole head
- Colors, body shapes, extras, undo and "Surprise me"
- Saved characters can be used in every video

**Voices**
- Text to speech, microphone recording and audio files
- Mouths that follow the loudness of the voice
- Many of the original voices for free, such as Joey, Salli, Ivy, Kendra, Kimberly,
  Justin, Eric and Brian (Amazon's voices come through NextUp's public demo)
- More of them with your own account at Acapela Cloud, Vocalware, Amazon Polly or
  iSpeech, or with Cepstral's voices installed on your computer

**Old videos**
- Opens classic movie ZIP files, with their characters, scenes, sounds and speech

![The character creator](docs/images/creator.png)

## Themes

| Theme | What you get |
| --- | --- |
| **Comedy World** | Character creator |
| **Lil' Peepz** | Character creator |
| **Anime** | Character creator |
| **Cartoon Classics** | Ready-made characters |
| **Stick Figure** | Ready-made characters |
| **Politics & Celebrity** | Ready-made characters |

Many more classic themes work too, including Ben 10, Domo, Chibi Peepz, Space
Citizens, Street Fighter and Star Trek. `zapper-cli themes` lists the ones you have.

![The Cartoon Classics theme](docs/images/cartoon-classics.png)

### What about Business Friendly?

It is not included, and it will not be. Vyond still uses that theme and charges for
it, so shipping it could get this project taken down. Support is meant to stay
optional, for people who have their own copy of the files.

## Getting started

Zapper is developed and tested on Linux. On Windows 11, double-click
`assets/windows/install.bat`: it installs what is missing, offers to download the
artwork, builds Zapper and adds it to the Start menu. The steps below do the same by
hand; start Zapper with `assets/windows/Zapper.bat` then.

**1. Install what it needs**

- [Rust](https://rustup.rs)
- `ffmpeg` (with `ffplay`), `espeak-ng` and `curl`
- For the microphone on Linux: `pw-record`, `parecord` or `arecord` (on Windows, `ffmpeg` does it)

**2. Get the classic artwork**

The themes are **not** in this repository. Zapper reads them from a copy of Wrapper:
Offline. Put `wrapper-offline-main` in your home folder, or point Zapper at its
store (the folder with `themelist.xml` in it). The fonts are found in the same copy:

```sh
export ZAPPER_ASSETS=/path/to/the/store
```

**3. Build and run**

```sh
cargo build --release
./target/release/zapper
```

To add Zapper to your application menu, run `sh assets/linux/install.sh`.

### From a terminal

```sh
zapper-cli import movie.zip movie.json
zapper-cli export movie.zip movie.mp4 --height 1080
```

`zapper-cli help` shows the rest.

## Good to know

- **Original voices are online.** The words of a line are sent to the website that
  makes the voice the first time it is spoken, and the sound is then kept on your
  computer. If the site does not answer, `espeak-ng` speaks instead. You can switch
  online voices off in the settings. Everything else works offline.
- **Your own voice accounts are optional.** You can connect them in the settings.
  Zapper keeps the key in a private file on your computer, never in a project, and
  does not keep a password. The company may charge you for what you use.
- **Cepstral's website no longer gives out sounds.** Zapper uses Cepstral's own
  program instead, if you have it. Sharing videos with those voices
  needs a licence from Cepstral.
- **Not every old voice is back.** The ones that are gone use `espeak-ng`.
- **It is still being worked on.** Save often, and expect a few rough edges.

## What is next

- Easier importing of custom themes, characters and other assets for mods
- More polish for the editor and the character creator

## For developers

- [How Zapper fits together](docs/ARCHITECTURE.md)
- [Animation rules](docs/ANIMATION.md), worked out from the original player
- [Importing classic movies](docs/IMPORTING.md)

Run the tests with `cargo test --workspace`. Tests that need the classic artwork
pass without doing anything when it is missing.

## License

Zapper's own code is under the [MIT License](LICENSE). That does not cover the
classic GoAnimate artwork, including what is seen in the screenshots, or the Droid
Sans fonts, which have their own license (Apache 2.0).

## Disclaimer

Zapper is a fan project. It is not affiliated with or endorsed by Vyond, GoAnimate
or Alvin Hung. The classic artwork, characters, sounds and names belong to their
owners.
