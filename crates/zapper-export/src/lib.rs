//! MP4 export: Zapper's compositor pipes raw RGBA frames into FFmpeg, with
//! the timeline mix encoded as AAC. No intermediate frame files are written.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;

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

/// Deletes a working file when the export ends, however it ends.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Render and encode the whole project. `progress` receives 0.0 … 1.0.
///
/// Returns notes about sounds that had to be left out. `out` is only replaced
/// once the new video is complete.
pub fn export_project(
    project: &Project,
    renderer: &mut StageRenderer,
    out: &Path,
    options: &ExportOptions,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<String>> {
    let duration = project.duration().max(1.0 / options.fps.max(1) as f32);
    let fps = options.fps.max(1);
    // Tolerate rounding in the summed scene lengths, which would add a frame.
    let total_frames = ((duration * fps as f32 - 0.01).ceil() as u32).max(1);
    // H.264 with 4:2:0 colour needs even dimensions.
    let width = options.width.max(2) & !1;
    let height = options.height.max(2) & !1;
    let mut notes = Vec::new();

    progress(0.0);

    std::fs::create_dir_all(cache_dir()).ok();
    static EXPORTS: AtomicU32 = AtomicU32::new(0);
    let id = format!(
        "{}-{}",
        std::process::id(),
        EXPORTS.fetch_add(1, Ordering::Relaxed)
    );
    let wav = TempFile(cache_dir().join(format!("mix-{id}.wav")));
    let wav_path = &wav.0;
    let mut have_audio = false;
    // Mouths follow the voices even in a video without sound.
    let mut mixer = AudioMixer::new();
    let mixed = mixer.mix_project(project, renderer.store(), renderer.catalog());
    renderer.set_voice_levels(std::sync::Arc::new(std::mem::take(&mut mixer.levels)));
    if options.include_audio {
        let pcm = mixed.context("mixing project audio")?;
        notes = mixer.warnings.clone();
        pcm.write_wav(wav_path)?;
        have_audio = !pcm.is_silent() && pcm.duration() > 0.05;
    }
    progress(0.08);

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let extension = out.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
    let part = TempFile(out.with_extension(format!("{id}.part.{extension}")));

    let size = format!("{width}x{height}");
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
        cmd.arg("-i").arg(wav_path);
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
            let bitrate = ((width as u64 * height as u64) / 66_000)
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
            .arg("192k");
    } else {
        cmd.arg("-an");
    }
    cmd.arg("-movflags")
        .arg("+faststart")
        // A line that runs past the last scene must not lengthen the video.
        .arg("-t")
        .arg(format!("{:.6}", total_frames as f64 / fps as f64))
        .arg(&part.0);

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
    // Each worker draws every n-th frame; they are collected in order.
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get().saturating_sub(2))
        .clamp(1, 8)
        .min(total_frames as usize);
    std::thread::scope(|scope| {
        let queues: Vec<_> = (0..workers)
            .map(|first| {
                let (tx, rx) = mpsc::sync_channel(2);
                let mut renderer = renderer.fork();
                scope.spawn(move || {
                    for frame in (first as u32..total_frames).step_by(workers) {
                        // Sample just inside the frame, so a cut never lands on
                        // the previous scene because of rounding.
                        let t = frame as f32 / fps as f32 + 0.0005;
                        let picture = renderer.render_project(project, t, width, height);
                        if tx.send(picture).is_err() {
                            return;
                        }
                    }
                });
                rx
            })
            .collect();
        for frame in 0..total_frames {
            let Ok(picture) = queues[frame as usize % workers].recv() else {
                write_error = Some(anyhow::anyhow!("drawing frame {frame} failed"));
                break;
            };
            if let Err(e) = stdin.write_all(picture.data()) {
                write_error = Some(anyhow::anyhow!("writing video frame: {e}"));
                break;
            }
            progress(0.08 + frame as f32 / total_frames as f32 * 0.9);
        }
    });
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
    std::fs::rename(&part.0, out)
        .with_context(|| format!("saving {}", out.display()))?;
    progress(1.0);
    Ok(notes)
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
