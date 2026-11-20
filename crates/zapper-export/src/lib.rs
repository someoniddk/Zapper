//! MP4 export: Zapper's compositor pipes raw RGBA frames into FFmpeg, with
//! the timeline mix encoded as AAC. No intermediate frame files are written.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use zapper_audio::AudioMixer;
use zapper_core::Project;
use zapper_render::StageRenderer;

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// x264 constant quality (lower is better).
    pub crf: u32,
    /// x264 speed preset (`ultrafast` … `veryslow`).
    pub preset: String,
    pub include_audio: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            width: 1100,
            height: 720,
            fps: 24,
            crf: 20,
            preset: "medium".into(),
            include_audio: true,
        }
    }
}

fn cache_dir() -> PathBuf {
    zapper_assets::store::AssetStore::cache_dir().join("export")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoEncoder {
    X264,
    OpenH264,
    Mpeg4,
}

fn available_encoders() -> String {
    static ENCODERS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ENCODERS
        .get_or_init(|| {
            Command::new("ffmpeg")
                .args(["-hide_banner", "-encoders"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default()
        })
        .clone()
}

fn pick_encoder() -> VideoEncoder {
    let list = available_encoders();
    if list.contains("libx264") {
        VideoEncoder::X264
    } else if list.contains("libopenh264") {
        VideoEncoder::OpenH264
    } else {
        VideoEncoder::Mpeg4
    }
}

/// Render and encode the whole project. `progress` receives 0.0 … 1.0.
pub fn export_project(
    project: &Project,
    renderer: &mut StageRenderer,
    out: &Path,
    options: &ExportOptions,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let duration = project.duration().max(1.0 / options.fps.max(1) as f32);
    let fps = options.fps.max(1);
    let total_frames = ((duration * fps as f32).ceil() as u32).max(1);

    progress(0.0);

    std::fs::create_dir_all(cache_dir()).ok();
    let wav_path = cache_dir().join("mix.wav");
    let mut have_audio = false;
    if options.include_audio {
        let mut mixer = AudioMixer::new();
        let pcm = mixer
            .mix_project(project, renderer.store(), renderer.catalog())
            .context("mixing project audio")?;
        pcm.write_wav(&wav_path)?;
        have_audio = !pcm.is_silent() && pcm.duration() > 0.05;
    }
    progress(0.08);

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).ok();
    }

    let size = format!("{}x{}", options.width.max(2), options.height.max(2));
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-y")
        .arg("-v")
        .arg("error")
        .arg("-f")
        .arg("rawvideo")
        .arg("-pix_fmt")
        .arg("rgba")
        .arg("-s")
        .arg(&size)
        .arg("-r")
        .arg(fps.to_string())
        .arg("-i")
        .arg("-");
    if have_audio {
        cmd.arg("-i").arg(&wav_path);
    }
    // This host's FFmpeg is often built without x264, but it ships OpenH264.
    // Pick the best available H.264 encoder; MPEG-4 Part 2 is the last resort.
    match pick_encoder() {
        VideoEncoder::X264 => {
            cmd.arg("-c:v")
                .arg("libx264")
                .arg("-preset")
                .arg(&options.preset)
                .arg("-crf")
                .arg(options.crf.min(51).to_string());
        }
        VideoEncoder::OpenH264 => {
            let bitrate = ((options.width as u64 * options.height as u64) / 66_000)
                .clamp(1500, 24_000);
            cmd.arg("-c:v")
                .arg("libopenh264")
                .arg("-b:v")
                .arg(format!("{bitrate}k"))
                .arg("-maxrate")
                .arg(format!("{}k", bitrate * 2));
        }
        VideoEncoder::Mpeg4 => {
            cmd.arg("-c:v")
                .arg("mpeg4")
                .arg("-q:v")
                .arg("3");
        }
    }
    cmd.arg("-pix_fmt").arg("yuv420p");
    if have_audio {
        cmd.arg("-c:a")
            .arg("aac")
            .arg("-b:a")
            .arg("192k")
            .arg("-shortest");
    } else {
        cmd.arg("-an");
    }
    cmd.arg("-movflags")
        .arg("+faststart")
        .arg(out);

    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting ffmpeg (is it installed?)")?;

    let mut stderr = child.stderr.take().expect("ffmpeg stderr");
    let stderr_reader = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stderr.read_to_string(&mut buf);
        buf
    });

    let mut stdin = child.stdin.take().expect("ffmpeg stdin");
    let mut write_error: Option<anyhow::Error> = None;
    for frame in 0..total_frames {
        let t = frame as f32 / fps as f32;
        let pixmap = renderer.render_project(
            project,
            t,
            options.width.max(2),
            options.height.max(2),
        );
        if let Err(e) = stdin.write_all(pixmap.data()) {
            write_error = Some(anyhow::anyhow!("writing video frame: {e}"));
            break;
        }
        let frac = frame as f32 / total_frames as f32;
        progress(0.08 + frac * 0.9);
    }
    drop(stdin);
    let status = child.wait().context("waiting for ffmpeg")?;
    let stderr = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        anyhow::bail!(
            "ffmpeg exited with {}: {}",
            status,
            stderr.trim().lines().last().unwrap_or("unknown error")
        );
    }
    if let Some(e) = write_error {
        return Err(e);
    }
    progress(1.0);
    Ok(())
}

/// Render one still frame (used by the asset previewer / thumbnailer).
pub fn export_frame(
    project: &Project,
    renderer: &mut StageRenderer,
    t: f32,
    width: u32,
    height: u32,
) -> tiny_skia::Pixmap {
    renderer.render_project(project, t, width, height)
}
