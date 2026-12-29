//! The microphone. Linux has its own recorders; on Windows FFmpeg records, which
//! Zapper needs anyway.

use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long a recorder may take to finish its file.
const PATIENCE: Duration = Duration::from_millis(1500);

pub struct Recorder {
    child: Child,
    /// The microphone, where Zapper has to choose one itself.
    pub name: Option<String>,
}

/// Start recording into a WAV file.
pub fn start(path: &Path) -> Result<Recorder, String> {
    if cfg!(windows) {
        start_ffmpeg(path)
    } else {
        start_linux(path)
    }
}

fn start_linux(path: &Path) -> Result<Recorder, String> {
    // Whichever recorder the system has.
    let tools: [(&str, &[&str]); 3] = [
        ("pw-record", &["--rate", "44100", "--channels", "1"]),
        ("parecord", &["--file-format=wav", "--rate=44100", "--channels=1"]),
        ("arecord", &["-q", "-f", "S16_LE", "-r", "44100", "-c", "1"]),
    ];
    for (tool, args) in tools {
        let started = Command::new(tool)
            .args(args)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(child) = started {
            return Ok(Recorder { child, name: None });
        }
    }
    Err("No recorder found. Install pipewire-utils or alsa-utils.".into())
}

fn start_ffmpeg(path: &Path) -> Result<Recorder, String> {
    let no_ffmpeg = |e: std::io::Error| format!("FFmpeg could not be started: {e}");
    // FFmpeg calls this a failure, but the list is there.
    let list = Command::new("ffmpeg")
        .args(["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"])
        .stdin(Stdio::null())
        .output()
        .map_err(no_ffmpeg)?;
    let mics = microphones(&String::from_utf8_lossy(&list.stderr));
    let wanted = std::env::var("ZAPPER_MIC").unwrap_or_default();
    let (name, id) = choose(mics, &wanted)?;
    let child = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "quiet", "-f", "dshow", "-audio_buffer_size", "50"])
        .args(["-i", &format!("audio={id}")])
        .args(["-ac", "1", "-ar", "44100", "-c:a", "pcm_s16le"])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(no_ffmpeg)?;
    Ok(Recorder { child, name: Some(name) })
}

/// The microphones in FFmpeg's list of devices: the name people know, and the
/// one to ask for. The second has no colons, which FFmpeg would trip over, and
/// tells two microphones of the same make apart.
fn microphones(list: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut in_mic = false;
    for line in list.lines() {
        let Some((before, rest)) = line.split_once('"') else { continue };
        let Some((name, after)) = rest.rsplit_once('"') else { continue };
        if before.contains("Alternative name") {
            if let (true, Some(mic)) = (in_mic, found.last_mut()) {
                mic.1 = name.into();
            }
            in_mic = false;
        } else {
            in_mic = after.contains("audio");
            if in_mic {
                found.push((name.into(), name.into()));
            }
        }
    }
    found
}

/// The microphone with `wanted` in its name, or the first one.
fn choose(mics: Vec<(String, String)>, wanted: &str) -> Result<(String, String), String> {
    let wanted = wanted.trim().to_lowercase();
    let names: Vec<String> = mics.iter().map(|m| m.0.clone()).collect();
    if names.is_empty() {
        return Err("No microphone found. Check that it is plugged in and allowed in Windows' privacy settings.".into());
    }
    mics.into_iter()
        .find(|m| m.0.to_lowercase().contains(&wanted))
        .ok_or_else(|| format!("ZAPPER_MIC fits none of these microphones: {}", names.join(", ")))
}

impl Recorder {
    /// Stop, and wait until the file is finished properly.
    pub fn stop(mut self) {
        if let Some(input) = self.child.stdin.as_mut() {
            // What a person would press to stop FFmpeg.
            let _ = input.write_all(b"q").and_then(|()| input.flush());
        } else {
            let _ = Command::new("kill").args(["-INT", &self.child.id().to_string()]).status();
        }
        let asked = Instant::now();
        while asked.elapsed() < PATIENCE {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[dshow @ 000001] "HD Webcam" (video)
[dshow @ 000001]   Alternative name "@device_pnp_\\?\usb#vid_1&mi_00#6&0#{65e8773d}\global"
[dshow @ 000001] "Microphone (Realtek(R) Audio)" (audio)
[dshow @ 000001]   Alternative name "@device_cm_{33D9A762}\wave_{AAAA}"
[dshow @ 000001] "Mikrofon: Größe 2" (audio)
[dshow @ 000001]   Alternative name "@device_cm_{33D9A762}\wave_{BBBB}"
[dshow @ 000001] "OBS Virtual Camera" (none)
[dshow @ 000001]   Alternative name "@device_sw_{860BB310}\{A3FCE0F5}"
dummy: Immediate exit requested"#;

    #[test]
    fn microphones_are_found_and_chosen() {
        let mics = microphones(LIST);
        let first = ("Microphone (Realtek(R) Audio)".to_string(), r"@device_cm_{33D9A762}\wave_{AAAA}".to_string());
        let second = ("Mikrofon: Größe 2".to_string(), r"@device_cm_{33D9A762}\wave_{BBBB}".to_string());
        assert_eq!(mics, [first.clone(), second.clone()]);
        assert_eq!(choose(mics.clone(), "").unwrap(), first);
        assert!(choose(mics.clone(), "webcam").is_err());
        assert_eq!(choose(mics.clone(), " mikrofon ").unwrap(), second);
        assert!(choose(mics, "nothing").unwrap_err().contains("Realtek"));
        assert!(choose(microphones("dummy: I/O error"), "").is_err());
    }
}
