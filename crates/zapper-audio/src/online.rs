//! Original voices, spoken by the public demo pages of their makers.
//!
//! The words of a line are sent to the voice's own website, once; the answer is
//! kept, so the line can be heard offline from then on. Nothing is sent unless
//! the program allows it with [`allow`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use zapper_assets::online_voices::{OnlineVoice, Service};
use zapper_assets::store::AssetStore;

static ALLOWED: AtomicBool = AtomicBool::new(false);
/// Services that did not answer, and when. They get a rest, so a movie with many
/// lines does not wait for each of them.
static SILENT: Mutex<Option<HashMap<Service, Instant>>> = Mutex::new(None);
const REST: Duration = Duration::from_secs(60);

/// Let lines be sent to the websites of original voices. Off by default.
pub fn allow(yes: bool) {
    ALLOWED.store(yes, Ordering::Relaxed);
}

pub fn allowed() -> bool {
    ALLOWED.load(Ordering::Relaxed)
}

fn kept(voice: &OnlineVoice, text: &str) -> PathBuf {
    let key = crate::hash_key(&format!("{}|{text}", voice.id()));
    AssetStore::app_data_dir().join("speech").join(format!("{key}.audio"))
}

/// Whether a line can be spoken without asking anybody.
pub fn is_kept(voice: &OnlineVoice, text: &str) -> bool {
    kept(voice, text.trim()).is_file()
}

/// The file with a spoken line, fetched if it is new.
pub(crate) fn speak(voice: &OnlineVoice, text: &str) -> Result<PathBuf> {
    let path = kept(voice, text);
    if path.is_file() {
        return Ok(path);
    }
    ensure!(allowed(), "original voices are switched off");
    let limit = voice.service.limit();
    ensure!(text.chars().count() <= limit, "lines for this voice can have {limit} characters");
    let rests = |silent: &mut Option<HashMap<Service, Instant>>| {
        let since = silent.get_or_insert_with(HashMap::new).get(&voice.service);
        since.is_some_and(|t| t.elapsed() < REST)
    };
    if rests(&mut SILENT.lock().unwrap_or_else(|e| e.into_inner())) {
        bail!("{} did not answer", voice.service.name());
    }
    let dir = path.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let part = dir.join(format!("part-{}-{n}", std::process::id()));
    let result = fetch(voice, text, &part).and_then(|()| {
        let heard = crate::run_decode(&part)?;
        ensure!(heard.duration() > 0.05, "the answer has no sound");
        std::fs::rename(&part, &path)?;
        Ok(())
    });
    let _ = std::fs::remove_file(&part);
    if let Err(e) = result {
        let mut silent = SILENT.lock().unwrap_or_else(|e| e.into_inner());
        silent.get_or_insert_with(HashMap::new).insert(voice.service, Instant::now());
        return Err(e.context(format!("{} did not answer", voice.service.name())));
    }
    Ok(path)
}

fn curl() -> Command {
    let mut c = Command::new("curl");
    // Addresses are taken literally, and only secure ones are followed.
    c.args(["-sSfg", "--proto", "=https", "--connect-timeout", "8", "--max-time", "40"])
        .args(["--max-filesize", "30000000", "-A", "Mozilla/5.0"])
        .stdin(Stdio::null());
    c
}

fn ask(command: &mut Command) -> Result<String> {
    let out = command.output().context("running curl (is it installed?)")?;
    ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The first address in an answer that starts and ends as it should.
fn address<'a>(answer: &'a str, start: &str, end: &str) -> Result<&'a str> {
    let from = answer.find(start).context("the answer has no sound in it")?;
    let rest = &answer[from..];
    let len = rest.find(end).context("the answer has no sound in it")? + end.len();
    let found = &rest[..len];
    let plain = |c: char| !c.is_whitespace() && !c.is_control() && !"\"'<>\\".contains(c);
    ensure!(found.len() < 400 && found.chars().all(plain), "the answer makes no sense");
    Ok(found)
}

fn fetch(voice: &OnlineVoice, text: &str, to: &Path) -> Result<()> {
    let field = |name: &str, value: &str| format!("{name}={value}");
    let save = |url: &str| ask(curl().arg("-o").arg(to).args(["--", url])).map(|_| ());
    match voice.service {
        Service::ReadLoud => {
            let page = ask(curl()
                .args(["--data-urlencode", &field("but1", text)])
                .args(["--data", "butS=0&butP=0&butPauses=0&butt0=Submit"])
                .arg(format!("https://readloud.net{}", voice.arg)))?;
            save(&format!("https://readloud.net{}", address(&page, "/tmp/", ".mp3")?))
        }
        Service::CereProc => {
            let answer = ask(curl()
                .args(["-H", "x-requested-with: XMLHttpRequest"])
                .args(["--data-urlencode", &field("text", text)])
                .args(["--data-urlencode", &field("voice", voice.arg)])
                .args(["--data", "form_id=live_demo_form"])
                .arg("https://app.cereproc.com/live-demo?ajax_form=1&_wrapper_format=drupal_ajax"))?;
            let answer = answer.replace("\\/", "/");
            save(address(&answer, "https://cerevoice.s3.amazonaws.com/", ".wav")?)
        }
        Service::Nuance => ask(curl()
            .arg("-o")
            .arg(to)
            .args(["-G", "--data-urlencode", &field("speak_text", text)])
            .args(["--data-urlencode", &field("voice_name", voice.arg)])
            .arg("https://voicedemo.codefactoryglobal.com/generate_audio.asp"))
        .map(|_| ()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_in_answers_are_checked() {
        let page = r#"<source src="/tmp/Hello_there_259.mp3" type="audio/mpeg">"#;
        assert_eq!(address(page, "/tmp/", ".mp3").unwrap(), "/tmp/Hello_there_259.mp3");
        assert!(address("nothing here", "/tmp/", ".mp3").is_err());
        assert!(address("/tmp/a b\"> <x .mp3", "/tmp/", ".mp3").is_err());
    }

    /// Asks the real websites. Run by hand: `cargo test -p zapper-audio -- --ignored`.
    #[test]
    #[ignore]
    fn every_service_still_answers() {
        for id in ["joey@readloud.net", "adam@cereproc.com", "nathan@codefactoryglobal.com"] {
            let voice = zapper_assets::online_voices::online_voice(id).unwrap();
            let to = std::env::temp_dir().join(format!("zapper-voice-{}", std::process::id()));
            fetch(voice, "Hello there & welcome, it's 100% free + fun!", &to).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            let heard = crate::run_decode(&to).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            let _ = std::fs::remove_file(&to);
            assert!((1.5..8.0).contains(&heard.duration()), "{id}: {} s", heard.duration());
        }
    }
}
