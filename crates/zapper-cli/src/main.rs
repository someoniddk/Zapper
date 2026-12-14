//! Command-line access to Zapper's importer, renderer and exporter.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use zapper_assets::catalog::CatalogCache;
use zapper_assets::import::import_zip;
use zapper_assets::store::AssetStore;
use zapper_core::Project;
use zapper_export::{export_project, ExportOptions};
use zapper_render::StageRenderer;

const USAGE: &str = "\
Zapper command line

  zapper-cli info   <movie>                 Describe a movie
  zapper-cli import <movie.zip> <out.json>  Convert a classic movie to a Zapper project
  zapper-cli frame  <movie> <seconds> <out.png>
  zapper-cli export <movie> <out.mp4>       Render a video
  zapper-cli themes                         List installed themes

<movie> is a classic movie ZIP or a Zapper project (.json).

Options for frame and export:
  --height <pixels>   Picture height (default 720); width follows the movie
  --fps <n>           Frames per second (default 24)
  --no-audio          Leave out the soundtrack
  --offline-voices    Speak every line with espeak-ng. Otherwise, lines with an
                      original voice are sent to that voice's website once.

Set ZAPPER_ASSETS to use a different asset store.";

struct Args {
    words: Vec<String>,
    height: u32,
    fps: u32,
    audio: bool,
    offline_voices: bool,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args> {
    let mut out = Args {
        words: Vec::new(),
        height: 720,
        fps: 24,
        audio: true,
        offline_voices: false,
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let mut number = |range: std::ops::RangeInclusive<u32>| -> Result<u32> {
            let text = args.next().with_context(|| format!("{arg} needs a number"))?;
            let n = text
                .parse()
                .with_context(|| format!("{arg}: '{text}' is not a number"))?;
            if !range.contains(&n) {
                bail!("{arg} must be between {} and {}", range.start(), range.end());
            }
            Ok(n)
        };
        match arg.as_str() {
            "--height" => out.height = number(64..=2160)?,
            "--fps" => out.fps = number(1..=60)?,
            "--no-audio" => out.audio = false,
            "--offline-voices" => out.offline_voices = true,
            "-h" | "--help" => out.words.insert(0, "help".into()),
            a if a.starts_with("--") => bail!("unknown option {a}"),
            _ => out.words.push(arg),
        }
    }
    Ok(out)
}

/// Extracted assets that only live as long as the command.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Movie {
    project: Project,
    renderer: StageRenderer,
    _temp: Option<TempDir>,
}

fn is_zip(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

fn import(path: &Path, dest: &Path) -> Result<Project> {
    let movie = import_zip(path, dest)?;
    for w in &movie.warnings {
        eprintln!("note: {w}");
    }
    let mut project = movie.project;
    project.assets_root = Some(std::path::absolute(dest)?.display().to_string());
    Ok(project)
}

fn open(path: &Path) -> Result<Movie> {
    let store = AssetStore::require_default()?;
    let (project, temp) = if is_zip(path) {
        let dir = std::env::temp_dir().join(format!("zapper-cli-{}", std::process::id()));
        let temp = TempDir(dir);
        (import(path, &temp.0)?, Some(temp))
    } else {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {}", path.display()))?;
        let mut project: Project = serde_json::from_str(&text)
            .with_context(|| format!("{} is not a Zapper project", path.display()))?;
        project.upgrade();
        (project, None)
    };
    let catalog = CatalogCache::new(store.clone()).get(&project.theme_id)?;
    let store = match &project.assets_root {
        Some(root) => store.with_extra_root(root),
        None => store,
    };
    Ok(Movie {
        renderer: StageRenderer::new(store, catalog),
        project,
        _temp: temp,
    })
}

fn size(project: &Project, height: u32) -> (u32, u32) {
    let shape = project.width.max(1) as f32 / project.height.max(1) as f32;
    (((height as f32 * shape / 2.0).round() as u32) * 2, height & !1)
}

fn run() -> Result<()> {
    let args = parse_args(std::env::args().skip(1))?;
    zapper_audio::online::allow(!args.offline_voices);
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["info", movie] => {
            let m = open(Path::new(movie))?;
            let p = &m.project;
            println!("{}", p.title);
            println!("theme {}, {}x{}, {:.2}s", p.theme_id, p.width, p.height, p.duration());
            for c in &p.cast {
                println!("cast: {}", c.name);
            }
            for (i, s) in p.scenes.iter().enumerate() {
                println!(
                    "scene {}: {:.2}s, {} characters, {} props, {} sounds, {} spoken lines",
                    i + 1,
                    s.duration,
                    s.actors.iter().filter(|a| !a.hidden).count(),
                    s.props.len(),
                    s.sounds.len(),
                    s.actors.iter().map(|a| a.speech.len()).sum::<usize>()
                );
            }
        }
        ["import", movie, out] => {
            let (movie, out) = (Path::new(movie), Path::new(out));
            if !is_zip(movie) {
                bail!("import needs a classic movie ZIP");
            }
            // The project refers to these files, so they stay next to it.
            let assets = out.with_extension("assets");
            if assets.exists() {
                bail!("{} already exists", assets.display());
            }
            let project = import(movie, &assets)?;
            std::fs::write(out, serde_json::to_vec_pretty(&project)?)
                .with_context(|| format!("writing {}", out.display()))?;
            println!("wrote {} and {}", out.display(), assets.display());
        }
        ["frame", movie, time, out] => {
            let time: f32 = time.parse().context("the time must be in seconds")?;
            let mut m = open(Path::new(movie))?;
            let (w, h) = size(&m.project, args.height);
            m.renderer
                .render_project(&m.project, time, w, h)
                .save_png(out)
                .with_context(|| format!("writing {out}"))?;
            println!("wrote {out}");
        }
        ["export", movie, out] => {
            let mut m = open(Path::new(movie))?;
            let (width, height) = size(&m.project, args.height);
            let options = ExportOptions {
                width,
                height,
                fps: args.fps,
                include_audio: args.audio,
                ..Default::default()
            };
            let mut last = 0;
            let notes = export_project(
                &m.project,
                &mut m.renderer,
                Path::new(out),
                &options,
                &mut |p| {
                    let tenth = (p * 10.0) as u32;
                    if tenth > last {
                        last = tenth;
                        eprintln!("{}%", tenth * 10);
                    }
                },
            )?;
            for n in notes {
                eprintln!("note: {n}");
            }
            println!("wrote {out}");
        }
        ["themes"] => {
            let catalogs = CatalogCache::new(AssetStore::require_default()?);
            for t in catalogs.summaries() {
                println!("{:<18}{}", t.id, t.name);
            }
        }
        [] | ["help", ..] => println!("{USAGE}"),
        _ => bail!("that command is not complete or not known\n\n{USAGE}"),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Result<Args> {
        parse_args(text.split_whitespace().map(str::to_string))
    }

    #[test]
    fn options_can_go_anywhere() {
        let a = args("export --height 1080 in.zip out.mp4 --no-audio").unwrap();
        assert_eq!(a.words, ["export", "in.zip", "out.mp4"]);
        assert_eq!((a.height, a.fps, a.audio), (1080, 24, false));
    }

    #[test]
    fn bad_options_are_explained() {
        for bad in ["--height", "--height tall", "--fps 0", "--wat"] {
            assert!(args(bad).is_err(), "{bad}");
        }
    }
}
