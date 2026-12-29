//! Original voices, spoken by the public demo pages of their makers, through the
//! user's own account, or by the maker's program on this computer.
//!
//! The words of a line are sent to the voice's own website, once; the answer is
//! kept, so the line can be heard offline from then on. Nothing is sent unless
//! the program allows it with [`allow`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::io::Write;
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
    for service in ACCOUNTS.iter().chain(&[Service::Cepstral]) {
        service.set_ready(usable(*service));
    }
    ALLOWED.store(yes, Ordering::Relaxed);
}

pub fn allowed() -> bool {
    ALLOWED.load(Ordering::Relaxed)
}

/// Keys of the user's own accounts. Read from a private file when first needed.
static KEYS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn keys_file() -> PathBuf {
    AssetStore::app_data_dir().join("voice-accounts.json")
}

fn with_keys<R>(use_them: impl FnOnce(&mut HashMap<String, String>) -> R) -> R {
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    use_them(keys.get_or_insert_with(|| {
        let data = std::fs::read(keys_file()).unwrap_or_default();
        serde_json::from_slice(&data).unwrap_or_default()
    }))
}

fn key(service: Service) -> Option<String> {
    with_keys(|k| k.get(service.name()).cloned())
}

/// Whether the user has stored their own account for this service. Polly works
/// without one (through NextUp), so being usable is not the same as signed in.
pub fn signed_in(service: Service) -> bool {
    key(service).is_some()
}

/// Services that need an account of the user's own.
pub const ACCOUNTS: [Service; 4] = [Service::Acapela, Service::ISpeech, Service::Vocalware, Service::Polly];

/// Whether a service can be asked: it is open to all, there is an account, or
/// its program is installed.
pub fn usable(service: Service) -> bool {
    match service {
        Service::Cepstral => swift().is_some(),
        _ => !service.needs_account() || key(service).is_some(),
    }
}

/// Whether one voice can be heard. Cepstral's are installed one by one.
pub fn has_voice(voice: &OnlineVoice) -> bool {
    match voice.service {
        Service::Cepstral => swift().is_some_and(|(_, voices)| voices.join(voice.arg).is_dir()),
        service => usable(service),
    }
}

/// Cepstral's `swift` and its voices. The programming language of that name has
/// a program called the same, but no voices next to it.
fn swift() -> Option<(PathBuf, PathBuf)> {
    let mut homes: Vec<PathBuf> = std::env::var_os("SWIFT_HOME").map(PathBuf::from).into_iter().collect();
    if cfg!(windows) {
        // Cepstral's 32-bit programs end up in the second one.
        let programs = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"];
        homes.extend(programs.iter().filter_map(std::env::var_os).map(|p| PathBuf::from(p).join("Cepstral")));
    } else {
        homes.push("/opt/swift".into());
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = homes.into_iter().flat_map(|home| [home.join("bin"), home]);
    find_swift(dirs.chain(std::env::split_paths(&path)))
}

/// The first folder with `swift` in it, and voices there or one folder up.
fn find_swift(dirs: impl Iterator<Item = PathBuf>) -> Option<(PathBuf, PathBuf)> {
    let name = format!("swift{}", std::env::consts::EXE_SUFFIX);
    dirs.filter(|dir| dir.join(&name).is_file()).find_map(|dir| {
        let mut homes = dir.ancestors().take(2);
        let voices = homes.find_map(|home| Some(home.join("voices")).filter(|v| v.is_dir()))?;
        Some((dir.join(&name), voices))
    })
}

/// Whether the parts of an account look right. They end up in requests, so
/// nothing strange may be in them.
fn check_key(service: Service, parts: &[&str]) -> Result<()> {
    let plain = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let number = |s: &str| !s.is_empty() && s.len() <= 12 && s.chars().all(|c| c.is_ascii_digit());
    let ok = match (service, parts) {
        (Service::Vocalware, [account, api, secret]) => {
            ensure!(number(account) && number(api), "the account ID and the API ID are numbers");
            !secret.is_empty() && secret.len() <= 200 && !secret.chars().any(char::is_control)
        }
        (Service::Polly, [id, secret]) => {
            let secret_ok = |c: char| c.is_ascii_alphanumeric() || "/+=".contains(c);
            (16..=128).contains(&id.len()) && plain(id) && (30..=128).contains(&secret.len()) && secret.chars().all(secret_ok)
        }
        (Service::Acapela | Service::ISpeech, [key]) => (8..=200).contains(&key.len()) && plain(key),
        _ => false,
    };
    ensure!(ok, "that does not look like a key of {}", service.name());
    Ok(())
}

/// Remember an account, or forget it with `None`. Vocalware wants the account
/// ID, the API ID and the secret phrase; Amazon the key ID and the secret key;
/// the others one key.
pub fn set_key(service: Service, parts: Option<&[&str]>) -> Result<()> {
    let key = match parts {
        Some(parts) => {
            let parts: Vec<&str> = parts.iter().map(|p| p.trim()).collect();
            check_key(service, &parts)?;
            Some(parts.join("\n"))
        }
        None => None,
    };
    let all = with_keys(|keys| {
        match key {
            Some(key) => keys.insert(service.name().into(), key),
            None => keys.remove(service.name()),
        };
        serde_json::to_vec_pretty(keys)
    })?;
    service.set_ready(usable(service));
    if let Some(silent) = SILENT.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        silent.remove(&service);
    }
    let path = keys_file();
    std::fs::create_dir_all(path.parent().context("no folder")?)?;
    // For nobody else's eyes, from the first byte on.
    let part = path.with_extension("tmp");
    let _ = std::fs::remove_file(&part);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&part)?.write_all(&all)?;
    std::fs::rename(&part, &path)?;
    Ok(())
}

/// Sign in to Acapela Cloud. Only the token it answers with is kept, not the
/// password.
pub fn sign_in_to_acapela(email: &str, password: &str) -> Result<()> {
    let body = serde_json::json!({ "email": email.trim(), "password": password }).to_string();
    let answer = ask_with(
        curl()
            .args(["-X", "POST", "-H", "Content-Type: application/json", "--data-binary", "@-"])
            .arg("https://www.acapela-cloud.com/api/login/"),
        &body,
    )
    .map_err(|e| match e.to_string() {
        e if e.contains("401") || e.contains("400") => anyhow::anyhow!("Acapela does not know this e-mail and password"),
        e => anyhow::anyhow!(e),
    })?;
    let answer: serde_json::Value = serde_json::from_str(&answer).context("the answer makes no sense")?;
    set_key(Service::Acapela, Some(&[answer["token"].as_str().context("the answer has no token")?]))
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
    if voice.service.is_local() {
        ensure!(has_voice(voice), "this voice of Cepstral is not installed here");
    } else {
        ensure!(allowed(), "original voices are switched off");
        ensure!(usable(voice.service), "{} needs an account (see Settings)", voice.service.name());
    }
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
        // With an account, one voice can be refused while others are fine.
        let why = e.to_string();
        if voice.service.needs_account() && ["400", "401", "403"].iter().any(|c| why.contains(c)) {
            bail!("{} refuses this voice: check your account and its credit", voice.service.name());
        }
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

/// Like [`ask`], with something secret that other programs should not see in
/// the list of running commands.
fn ask_with(command: &mut Command, secret: &str) -> Result<String> {
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().context("running curl (is it installed?)")?;
    if let Some(mut input) = child.stdin.take() {
        // A failure shows in the answer.
        let _ = input.write_all(secret.as_bytes());
    }
    let out = child.wait_with_output()?;
    ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A field of a form; curl escapes everything after the first `=`.
fn field(name: &str, value: &str) -> String {
    format!("{name}={value}")
}

/// What to run for a voice that needs an account, and what to tell it in
/// private.
fn with_account(voice: &OnlineVoice, text: &str, to: &Path, key: &str) -> (Command, String) {
    let mut command = curl();
    command.arg("-o").arg(to);
    let secret = match voice.service {
        // https://www.acapela-cloud.com/docs_api/
        Service::Acapela => {
            command.args(["-G", "-H", "@-", "--data", "output=stream&type=mp3"]);
            command.arg("--url").arg("https://www.acapela-cloud.com/api/command/");
            format!("Authorization: Token {key}")
        }
        // https://www.vocalware.com/support/reference
        Service::Vocalware => {
            let ids: Vec<&str> = voice.arg.split(':').collect();
            let parts: Vec<&str> = key.split('\n').collect();
            let (&[engine, language, id], &[account, api, phrase]) = (&ids[..], &parts[..]) else {
                return (command, String::new());
            };
            let text = text.trim();
            let sum = md5(&format!("{engine}{language}{id}{text}mp3{account}{api}{phrase}"));
            command.args(["--data", "@-", "--data-urlencode", &field("TXT", text)]);
            command.arg("--url").arg("https://www.vocalware.com/tts/gen.php");
            return (command, format!("EID={engine}&LID={language}&VID={id}&EXT=mp3&ACC={account}&API={api}&CS={sum}"));
        }
        // https://docs.aws.amazon.com/polly/latest/dg/API_SynthesizeSpeech.html
        Service::Polly => {
            let (name, engine) = voice.arg.split_once(':').unwrap_or((voice.arg, "standard"));
            let body = serde_json::json!({ "OutputFormat": "mp3", "Engine": engine, "VoiceId": name, "Text": text });
            command.args(["--aws-sigv4", "aws:amz:us-east-1:polly", "-K", "-"]);
            command.args(["-H", "Content-Type: application/json", "--data-raw", &body.to_string()]);
            command.arg("--url").arg("https://polly.us-east-1.amazonaws.com/v1/speech");
            return (command, format!("user = \"{}\"\n", key.replace('\n', ":")));
        }
        // https://www.ispeech.org/api/
        _ => {
            command.args(["--data", "@-", "--data", "action=convert&format=mp3"]);
            command.arg("--url").arg("https://api.ispeech.org/api/rest");
            format!("apikey={key}")
        }
    };
    command.args(["--data-urlencode", &field("voice", voice.arg)]);
    command.args(["--data-urlencode", &field("text", text)]);
    (command, secret)
}

/// Let Cepstral's program say a line. The words go through a file: on the command
/// line it would take some of them for options or names of files.
fn say_here(voice: &OnlineVoice, text: &str, to: &Path) -> Result<()> {
    let (program, _) = swift().context("Cepstral is not installed")?;
    let words = to.with_extension("txt");
    let sound = to.with_extension("wav");
    std::fs::write(&words, text)?;
    let out = Command::new(program).args(["-n", voice.arg, "-o"]).arg(&sound).arg("-f").arg(&words).stdin(Stdio::null()).output();
    let _ = std::fs::remove_file(&words);
    let out = out.context("running Cepstral's swift")?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&sound);
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    std::fs::rename(&sound, to).context("Cepstral's swift wrote no sound")
}

/// The sum Vocalware checks a request with (RFC 1321).
fn md5(text: &str) -> String {
    const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut data = text.as_bytes().to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend(bits.to_le_bytes());
    let mut sum: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in data.chunks_exact(64) {
        let word = |i: usize| u32::from_le_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        let [mut a, mut b, mut c, mut d] = sum;
        for i in 0..64 {
            let (mixed, at) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let constant = (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32;
            let next = a.wrapping_add(mixed).wrapping_add(constant).wrapping_add(word(at));
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(next.rotate_left(TURNS[i / 16][i % 4]));
        }
        for (s, v) in sum.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    sum.iter().flat_map(|v| v.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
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
        Service::Cepstral => say_here(voice, text, to),
        // Amazon's voices are free through NextUp's public demo; the user's own
        // AWS account, if they add one, is used instead.
        Service::Polly => match key(Service::Polly) {
            Some(key) => {
                let (mut command, secret) = with_account(voice, text, to, &key);
                ask_with(&mut command, &secret).map(|_| ())
            }
            None => fetch_nextup(voice, text, to),
        },
        Service::Acapela | Service::ISpeech | Service::Vocalware => {
            let key = key(voice.service).context("no account")?;
            let (mut command, secret) = with_account(voice, text, to, &key);
            ask_with(&mut command, &secret).map(|_| ())
        }
    }
}

/// Fetch one of Amazon's voices through NextUp's free demo, without an account.
/// The demo hands back a short-lived signed address at Amazon; the sound is then
/// fetched from there.
fn fetch_nextup(voice: &OnlineVoice, text: &str, to: &Path) -> Result<()> {
    // The demo uses the older standard engine, so any ":neural" is dropped.
    let name = voice.arg.split(':').next().unwrap_or(voice.arg);
    let language = format!("{}-{}", voice.language, voice.country);
    let answer = ask(curl()
        .args(["-G", "--data-urlencode", &field("voice", name)])
        .args(["--data-urlencode", &field("language", &language)])
        .args(["--data-urlencode", &field("text", text)])
        .arg("https://nextup.com/ivona/php/nextup-polly/CreateSpeech/CreateSpeechGet3.php"))?;
    let url = answer.trim();
    ensure!(url.starts_with("https://") && url.len() < 2000 && !url.contains(char::is_whitespace), "no sound came back");
    ask(curl().arg("-o").arg(to).args(["--", url])).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_is_only_found_with_its_voices() {
        let root = std::env::temp_dir().join(format!("zapper-swift-{}", std::process::id()));
        let name = format!("swift{}", std::env::consts::EXE_SUFFIX);
        for dir in ["language/bin", "in-bin/bin", "in-bin/voices/David", "flat/voices"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for dir in ["language/bin", "in-bin/bin", "flat"] {
            std::fs::write(root.join(dir).join(&name), "").unwrap();
        }
        let find = |dirs: &[&str]| find_swift(dirs.iter().map(|d| root.join(d)));
        let expected = |dir: &str, voices: &str| Some((root.join(dir).join(&name), root.join(voices)));
        assert_eq!(find(&["nowhere", "language/bin"]), None);
        assert_eq!(find(&["language/bin", "in-bin/bin"]), expected("in-bin/bin", "in-bin/voices"));
        assert_eq!(find(&["flat"]), expected("flat", "flat/voices"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn addresses_in_answers_are_checked() {
        let page = r#"<source src="/tmp/Hello_there_259.mp3" type="audio/mpeg">"#;
        assert_eq!(address(page, "/tmp/", ".mp3").unwrap(), "/tmp/Hello_there_259.mp3");
        assert!(address("nothing here", "/tmp/", ".mp3").is_err());
        assert!(address("/tmp/a b\"> <x .mp3", "/tmp/", ".mp3").is_err());
    }

    #[test]
    fn only_things_that_look_like_keys_are_kept() {
        for bad in ["", "short", "two words here", "line\nbreak-in-it", "a&action=other"] {
            assert!(check_key(Service::ISpeech, &[bad]).is_err(), "{bad:?}");
            assert!(check_key(Service::Polly, &["AKIAIOSFODNN7EXAMPLE", bad]).is_err(), "{bad:?}");
        }
        assert!(check_key(Service::Vocalware, &["12", "34", "my secret phrase"]).is_ok());
        assert!(check_key(Service::Vocalware, &["12&ACC=1", "34", "phrase"]).is_err());
        assert!(check_key(Service::Vocalware, &["12"]).is_err());
        assert!(usable(Service::ReadLoud));
    }

    #[test]
    fn keys_are_never_on_the_command_line() {
        for id in ["will@acapela-cloud.com", "michael@ispeech.org"] {
            let voice = zapper_assets::online_voices::online_voice(id).expect(id);
            let (command, secret) = with_account(voice, "Hi & @you", Path::new("to.mp3"), "my-secret-key");
            let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
            assert!(secret.ends_with("my-secret-key"));
            assert!(!args.iter().any(|a| a.contains("my-secret-key")), "{args:?}");
            assert!(args.contains(&field("text", "Hi & @you")) && args.contains(&field("voice", voice.arg)));
            assert!(args.iter().any(|a| a.starts_with("https://")));
        }
    }

    /// The example in Vocalware's manual is not complete, so this checks the
    /// order of the fields and the sum itself.
    #[test]
    fn vocalware_requests_are_signed() {
        assert_eq!(md5(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5(&"a".repeat(1)), "0cc175b9c0f1b6a831c399e269772661");
        assert_eq!(md5(&"a".repeat(55)), "ef1772b6dff9a122358552954ad0df65");
        assert_eq!(md5(&"a".repeat(56)), "3b0c8ac703f828b04c6c197006d17218");
        assert_eq!(md5(&"a".repeat(57)), "652b906d60af96844ebd21b674f35e93");
        assert_eq!(md5(&"a".repeat(63)), "b06521f39153d618550606be297466d5");
        assert_eq!(md5(&"a".repeat(64)), "014842d480b571495a4a0363793f7367");
        assert_eq!(md5(&"a".repeat(65)), "c743a45e0d2e6a95cb859adae0248435");
        assert_eq!(md5(&"a".repeat(119)), "8a7bd0732ed6a28ce75f6dabc90e1613");
        assert_eq!(md5(&"a".repeat(120)), "5f61c0ccad4cac44c75ff505e1f1e537");
        assert_eq!(md5(&"a".repeat(121)), "f6acfca2d47c87f2b14ca038234d3614");
        assert_eq!(md5(&"a".repeat(1000)), "cabe45dcc9ae5b66ba86600cca6b8ba8");
        assert_eq!(md5("Grüße, naïve 日本"), "69d4c8ae47c8511e80471406206833e5");
        let voice = zapper_assets::online_voices::online_voice("paul@vocalware.com").unwrap();
        let (command, secret) = with_account(voice, " Hi & bye ", Path::new("to"), "12\n34\nmy phrase");
        let sum = md5("312Hi & byemp31234my phrase");
        assert_eq!(secret, format!("EID=3&LID=1&VID=2&EXT=mp3&ACC=12&API=34&CS={sum}"));
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(args.contains(&"TXT=Hi & bye".to_string()) && !args.iter().any(|a| a.contains("phrase")));
    }

    #[test]
    fn amazon_requests_are_signed_by_curl() {
        let voice = zapper_assets::online_voices::online_voice("justin@aws.amazon.com").unwrap();
        let (command, secret) = with_account(voice, "Say \"hi\"", Path::new("to"), "ID\nSECRET/+=");
        assert_eq!(secret, "user = \"ID:SECRET/+=\"\n");
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(!args.iter().any(|a| a.contains("SECRET")));
        let body = args.iter().find(|a| a.starts_with('{')).unwrap();
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!((&body["VoiceId"], &body["Engine"], &body["Text"]), (&"Justin".into(), &"neural".into(), &"Say \"hi\"".into()));
    }

    /// Asks the real websites. Run by hand: `cargo test -p zapper-audio -- --ignored`.
    #[test]
    #[ignore]
    fn every_service_still_answers() {
        for id in ["joey@readloud.net", "adam@cereproc.com", "nathan@codefactoryglobal.com", "salli@aws.amazon.com"] {
            let voice = zapper_assets::online_voices::online_voice(id).unwrap();
            let to = std::env::temp_dir().join(format!("zapper-voice-{}", std::process::id()));
            fetch(voice, "Hello there & welcome, it's 100% free + fun!", &to).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            let heard = crate::run_decode(&to).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            let _ = std::fs::remove_file(&to);
            assert!((1.5..8.0).contains(&heard.duration()), "{id}: {} s", heard.duration());
        }
    }
}
