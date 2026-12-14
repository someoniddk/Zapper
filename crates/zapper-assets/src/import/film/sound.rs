//! Timeline sounds, TTS speech cues, and sound/asset linkage.

use std::collections::BTreeMap;

use zapper_core::{Actor, Character, Project, Scene, SoundClip, SpeechCue};

use super::super::map_legacy_voice;
use crate::xml::XmlNode;

const FPS: f32 = 24.0;

/// Attach the film's global `<sound>` list to scenes. Sound start/stop are
/// 1-based global timeline frames; TTS sounds become speech cues on the actor
/// named by `<linkage>`, everything else becomes a timeline sound clip.
pub fn attach_sounds(film: &XmlNode, project: &mut Project, warnings: &mut Vec<String>) {
    let mut linkage: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for l in film.children_named("linkage") {
        let t = l.text_trim();
        let Some((sound, rest)) = t.split_once(",~~~") else {
            continue;
        };
        let Some((target, scene)) = rest.split_once(',') else {
            continue;
        };
        linkage
            .entry(sound.to_string())
            .or_default()
            .push((target.to_string(), scene.trim_matches('~').to_string()));
    }

    let mut starts = Vec::with_capacity(project.scenes.len());
    let mut acc = 0.0;
    for scene in &project.scenes {
        starts.push(acc);
        acc += scene.duration;
    }
    let total = acc;

    for s in film.children_named("sound") {
        let id = s.attr("id").unwrap_or("").to_string();
        let Some(sfile) = s.child_text("sfile") else {
            continue;
        };
        let start_f = s.child_text("start").and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        let stop_f = s.child_text("stop").and_then(|v| v.parse::<f32>().ok()).unwrap_or(start_f);
        let start = ((start_f - 1.0) / FPS).clamp(0.0, total.max(0.0));
        let duration = ((stop_f - start_f + 1.0) / FPS).max(0.05);
        let idx = starts
            .iter()
            .rposition(|s| *s <= start + 0.0001)
            .unwrap_or(0)
            .min(project.scenes.len() - 1);
        let local = (start - starts[idx]).max(0.0);
        let fade = |name: &str| {
            s.child(name)
                .and_then(|f| f.attr("duration"))
                .and_then(|d| d.parse::<f32>().ok())
                .map(|frames| frames / FPS)
                .unwrap_or(0.0)
        };

        // A sound that was split or cropped plays only a part of its file.
        let cut = |name: &str| s.child_text(name).and_then(|v| v.trim().parse::<f32>().ok());
        let trim = cut("trimStart").map_or(0.0, |f| (f - 1.0).max(0.0) / FPS);
        let cropped = trim > 0.0 || cut("trimEnd").is_some_and(|f| f > 1.0);

        if s.attr("tts") == Some("1") {
            let Some(data) = s.child("ttsdata") else {
                warnings.push(format!("TTS sound {id} has no ttsdata"));
                continue;
            };
            let text = data.child_text("text").unwrap_or("").to_string();
            if text.trim().is_empty() {
                continue;
            }
            let voice = map_legacy_voice(data.child_text("voice").unwrap_or(""));
            let pitch = data.child_text("pitch").and_then(|v| v.parse().ok()).unwrap_or(0);
            let speed = data.child_text("speed").and_then(|v| v.parse().ok()).unwrap_or(0);
            let links = linkage.get(&id).cloned().unwrap_or_default();
            let mut spoken = false;
            for (target, scene) in &links {
                let Some(si) = project.scenes.iter().position(|sc| sc.id == *scene) else {
                    continue;
                };
                let scene_local = (start - starts[si]).max(0.0);
                if let Some(bubble) = project.scenes[si]
                    .bubbles
                    .iter_mut()
                    .find(|b| b.id == *target)
                {
                    bubble.start = scene_local;
                    bubble.duration = duration;
                    if bubble.text.trim().is_empty() {
                        bubble.text = text.clone();
                    }
                }
                if let Some(actor) = project.scenes[si]
                    .actors
                    .iter_mut()
                    .find(|a| a.id == *target)
                {
                    actor.speech.push(SpeechCue {
                        time: (scene_local - actor.start).max(0.0),
                        duration,
                        text: text.clone(),
                        voice: voice.clone(),
                        pitch,
                        speed,
                        audio_file: None,
                        estimate: false,
                        // Classic exports never auto-drew speech bubbles; any
                        // bubble in the archive is a separate `bubbleAsset`
                        // and is imported as a scene bubble.
                        show_bubble: false,
                        volume: 1.0,
                        trim,
                        whole: cropped.then_some(0.0),
                    });
                    spoken = true;
                }
            }
            if !spoken {
                // Narration, or a line whose speaker is gone. It still has to be
                // heard, so an invisible narrator says it.
                narrator(&mut project.scenes[idx]).speech.push(SpeechCue {
                    time: local,
                    duration,
                    text,
                    voice,
                    pitch,
                    speed,
                    audio_file: None,
                    estimate: false,
                    show_bubble: false,
                    volume: 1.0,
                    trim,
                    whole: cropped.then_some(0.0),
                });
            }
        } else {
            let volume = s.attr("vol").and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
            project.scenes[idx].sounds.push(SoundClip {
                id: if id.is_empty() { zapper_core::new_id("sound") } else { id },
                asset_id: sfile.to_string(),
                name: sfile.to_string(),
                start: local,
                duration,
                volume,
                fade_in: fade("fadein"),
                fade_out: fade("fadeout"),
                file: None,
                looped: false,
                trim,
            });
        }
    }
}

/// The scene's hidden speaker for lines that belong to no character.
fn narrator(scene: &mut Scene) -> &mut Actor {
    const ID: &str = "narrator";
    let i = match scene.actors.iter().position(|a| a.id == ID) {
        Some(i) => i,
        None => {
            let mut actor = Actor::new(&Character::default(), 0);
            actor.id = ID.into();
            actor.name = "Narrator".into();
            actor.hidden = true;
            scene.actors.push(actor);
            scene.actors.len() - 1
        }
    };
    &mut scene.actors[i]
}
