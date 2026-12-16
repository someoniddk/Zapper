//! Film XML (`movie.xml`) to Zapper project conversion.

use std::collections::BTreeMap;

use anyhow::Result;
use zapper_core::{
    ActionCue, Actor, Character, CharacterKind, EffectObject, MotionPath, MotionPoint, Project,
    PropObject, Scene, SceneBackground, ScriptedEffect,
};

use super::{legacy_color, num_at, nums};
use crate::xml::XmlNode;

mod camera;
mod motion;
mod sound;

pub use camera::{bubble_from_asset, camera_from_effect};
use motion::{motion_windows, whole_scene, MotionWindow, Spline};

const SCREEN_WIDTH: f32 = 550.0;
const SCREEN_HEIGHT: f32 = 354.0;
const WIDE_HEIGHT: f32 = 310.0;
/// The movie screen lives at this offset inside the studio's canvas
/// (`AnimeConstants.SCREEN_X` / `SCREEN_Y` in the original player). Movie XML
/// stores stage coordinates, so subtract the offset when importing into
/// Zapper's screen-local space.
const SCREEN_X: f32 = 47.0;
const SCREEN_Y: f32 = 24.0;
const WIDE_SCREEN_Y: f32 = 46.0;

fn screen_offset(wide: bool) -> (f32, f32) {
    (SCREEN_X, if wide { WIDE_SCREEN_Y } else { SCREEN_Y })
}

pub fn project_from_film(
    film: &XmlNode,
    cast: &[Character],
    char_by_ugc: &BTreeMap<String, (String, bool)>,
    theme_id: &str,
    warnings: &mut Vec<String>,
) -> Result<Project> {
    let wide = film.attr("isWide") == Some("1");
    let title = film
        .child("meta")
        .and_then(|m| m.child_text("title"))
        .unwrap_or("Imported video")
        .to_string();
    let mut project = Project {
        title,
        theme_id: theme_id.to_string(),
        width: SCREEN_WIDTH as u32,
        height: if wide { WIDE_HEIGHT } else { SCREEN_HEIGHT } as u32,
        fps: 24,
        scenes: Vec::new(),
        cast: cast.to_vec(),
        ..Default::default()
    };

    let mut scene_nodes: Vec<&XmlNode> = film.children_named("scene").collect();
    scene_nodes.sort_by_key(|s| s.attr("index").and_then(|i| i.parse::<u32>().ok()).unwrap_or(0));
    let offset = screen_offset(wide);
    for node in scene_nodes {
        project.scenes.push(scene_from_xml(
            node,
            char_by_ugc,
            wide,
            offset,
            warnings,
        ));
    }
    if project.scenes.is_empty() {
        anyhow::bail!("movie.xml has no scenes");
    }
    add_stock_cast(film, &mut project);
    for scene in &mut project.scenes {
        for actor in &mut scene.actors {
            if let Some(c) = project.cast.iter().find(|c| c.id == actor.character_id) {
                actor.name = c.name.clone();
            }
        }
    }
    continue_actions(&mut project.scenes);
    sound::attach_sounds(film, &mut project, warnings);
    Ok(project)
}

/// Add every ready-made character the film uses to the cast.
fn add_stock_cast(film: &XmlNode, project: &mut Project) {
    let actions = film
        .children_named("scene")
        .flat_map(|s| s.children_named("char"))
        .filter_map(|c| c.child("action"));
    for action in actions {
        let Some((theme, id, _)) = stock_ref(action.text_trim()) else {
            continue;
        };
        let character = stock_character(theme, id);
        if project.character(&character.id).is_some() {
            continue;
        }
        // One from another theme is drawn with that theme's art.
        project.cast.push(character);
    }
}

fn scene_from_xml(
    node: &XmlNode,
    char_by_ugc: &BTreeMap<String, (String, bool)>,
    wide: bool,
    offset: (f32, f32),
    warnings: &mut Vec<String>,
) -> Scene {
    let duration = node
        .attr("adelay")
        .and_then(|s| s.parse::<f32>().ok())
        .map(|frames| frames / super::LEGACY_FPS)
        .unwrap_or(4.0)
        .max(0.1);
    let mut scene = Scene {
        id: node.attr("id").unwrap_or("").to_string(),
        // The file counts scenes from zero.
        name: format!(
            "Scene {}",
            node.attr("index").and_then(|i| i.parse::<u32>().ok()).unwrap_or(0) + 1
        ),
        duration,
        ..Default::default()
    };
    if scene.id.is_empty() {
        scene.id = zapper_core::new_id("scene");
    }

    if let Some(bg) = node.child("bg") {
        let mut background = SceneBackground {
            name: bg.child_text("file").map(asset_name).unwrap_or_default(),
            file: bg.child_text("file").map(|s| s.to_string()),
            color: node.attr("color").and_then(legacy_color),
            flip: bg.attr("xscale").and_then(|s| s.parse::<f32>().ok()).is_some_and(|s| s < 0.0),
            ..Default::default()
        };
        if bg.attr("hidden") == Some("Y") {
            background.file = None;
        }
        for c in bg.children_named("color") {
            if let (Some(role), Some(hex)) = (c.attr("r"), legacy_color(c.text_trim())) {
                background.colors.insert(role.to_string(), hex);
            }
        }
        scene.background = Some(background);
    }

    let mut has_shot = false;
    for ea in node.children_named("effectAsset") {
        let kind = ea.child("effect").and_then(|e| e.attr("type")).unwrap_or("");
        match kind {
            "ZOOM" if !has_shot => {
                if let Some(cam) = camera_from_effect(ea, wide, duration) {
                    scene.camera = cam;
                    has_shot = true;
                    // The player wrapped each effect around everything listed
                    // before it, so the camera films what came first.
                    for e in &mut scene.effects {
                        e.inside_camera = true;
                    }
                }
            }
            "ZOOM" => {}
            "ANIME" => scene.effects.extend(effect_from_xml(ea, offset)),
            _ if scripted_effect(ea).is_some() => {
                scene.effects.extend(scripted_effect(ea));
            }
            _ => {
                let note = format!(
                    "the \"{}\" effect is not supported yet and was left out",
                    kind.to_lowercase()
                );
                if !warnings.contains(&note) {
                    warnings.push(note);
                }
            }
        }
    }

    let windows = motion_windows(node, duration);
    let window = |n: &XmlNode| {
        n.attr("id")
            .and_then(|id| windows.get(id).copied())
            .unwrap_or_else(|| whole_scene(duration))
    };
    for c in node.children_named("char") {
        if let Some(actor) = actor_from_xml(c, char_by_ugc, window(c), offset, warnings) {
            scene.actors.push(actor);
        }
    }
    for p in node.children_named("prop") {
        scene.props.push(prop_from_xml(p, window(p), offset));
    }
    for b in node.children_named("bubbleAsset") {
        if let Some(bubble) = bubble_from_asset(b, duration, offset) {
            scene.bubbles.push(bubble);
        }
    }
    scene
}

/// Split `ugc.<charid>.<action>.xml` into (ugc id, action id).
fn action_ref(s: &str) -> Option<(String, String)> {
    let rest = s.strip_prefix("ugc.")?.strip_suffix(".xml")?;
    let (id, action) = rest.split_once('.')?;
    Some((id.to_string(), action.to_string()))
}

/// Split a ready-made character's `<theme>.<charid>.<action>.swf`.
fn stock_ref(s: &str) -> Option<(&str, &str, &str)> {
    let (theme, rest) = s.strip_suffix(".swf")?.split_once('.')?;
    let (id, action) = rest.rsplit_once('.')?;
    (theme != "ugc").then_some((theme, id, action))
}

/// Cast entry for a ready-made character used by a movie.
fn stock_character(theme: &str, id: &str) -> Character {
    Character {
        id: format!("stock_{theme}_{id}"),
        name: id.trim_end_matches("_char").replace('_', " "),
        theme_id: theme.to_string(),
        kind: CharacterKind::Prebuilt,
        prebuilt_id: Some(id.to_string()),
        ..Default::default()
    }
}

fn actor_from_xml(
    node: &XmlNode,
    char_by_ugc: &BTreeMap<String, (String, bool)>,
    window: MotionWindow,
    offset: (f32, f32),
    warnings: &mut Vec<String>,
) -> Option<Actor> {
    let who = node.attr("id").unwrap_or("?");
    let Some(action_node) = node.child("action") else {
        warnings.push(format!("character {who} has no action and was skipped"));
        return None;
    };
    let file = action_node.text_trim();
    let (character_id, faces_left, action) = if let Some((ugc_id, action)) = action_ref(file) {
        let Some((character_id, faces_left)) = char_by_ugc.get(&ugc_id).cloned() else {
            warnings.push(format!(
                "character {who} is missing from the archive (ugc.char.{ugc_id}.xml)"
            ));
            return None;
        };
        (character_id, faces_left, action)
    } else if let Some((theme, id, action)) = stock_ref(file) {
        (stock_character(theme, id).id, true, action.to_string())
    } else {
        warnings.push(format!("character {who} uses an unknown action file: {file}"));
        return None;
    };
    let id = node.attr("id").unwrap_or("").to_string();
    let (ox, oy) = offset;

    let xs = nums(node.child_text("x").unwrap_or("275"));
    let ys = nums(node.child_text("y").unwrap_or("300"));
    let scales = nums(node.child_text("xscale").unwrap_or("1"));
    let heights = match node.child_text("yscale") {
        Some(v) => nums(v),
        None => scales.clone(),
    };
    let rots = nums(node.child_text("rotation").unwrap_or("0"));
    let faces = nums(action_node.attr("face").unwrap_or("1"));
    let raw_x = |i: usize| num_at(&xs, i, 275.0 + ox);
    let raw_y = |i: usize| num_at(&ys, i, 300.0 + oy);

    let mut actor = Actor {
        id: if id.is_empty() { zapper_core::new_id("actor") } else { id.clone() },
        character_id,
        name: id,
        x: raw_x(0) - ox,
        y: raw_y(0) - oy,
        scale: num_at(&scales, 0, 1.0),
        stretch: num_at(&heights, 0, 1.0) / num_at(&scales, 0, 1.0).max(0.01),
        rotation: num_at(&rots, 0, 0.0),
        // face=1 means the character's default facing; clips face left natively.
        flip: (num_at(&faces, 0, 1.0) < 0.0) == faces_left,
        opacity: 1.0,
        layer: node.attr("index").and_then(|s| s.parse().ok()).unwrap_or(1),
        start: 0.0,
        duration: 0.0,
        cues: vec![ActionCue {
            time: 0.0,
            action_id: action,
            facial_id: None,
            looped: true,
            phase: 0.0,
            speed: 1.0,
        }],
        speech: Vec::new(),
        hidden: false,
        locked: false,
        // Legacy movies position the character clip's skeleton origin, not
        // its feet.
        anchor: zapper_core::ActorAnchor::Origin,
        motion: None,
        look_at_camera: node.attr("faceCamera") == Some("true"),
        held: node
            .child("prop")
            .and_then(|p| p.child_text("file"))
            .filter(|file| !file.is_empty())
            .map(str::to_string),
        worn: node
            .child("wear")
            .and_then(|p| p.child_text("file"))
            .filter(|file| !file.is_empty())
            .map(str::to_string),
        enter: None,
        exit: None,
    };

    if let Some(head) = node.child("head").and_then(|h| h.child_text("file")) {
        // ugc.<charid>.head.<facial>.xml
        if let Some(rest) = head.strip_prefix("ugc.") {
            if let Some((_, facial)) = rest.split_once(".head.") {
                actor.cues[0].facial_id =
                    Some(facial.trim_end_matches(".xml").to_string());
            }
        } else if let Some((_, facial)) = head.rsplit_once(".head.") {
            // <theme>.<charid>.head.<facial>.swf
            actor.cues[0].facial_id = Some(facial.trim_end_matches(".swf").to_string());
        }
    }

    let flip = actor.flip;
    let keys = motion_keys(node, &xs, &ys, &scales, &heights, &rots, flip, window, offset);
    let moved = keys.windows(2).any(|p| {
        (p[0].x - p[1].x).abs() > 0.001
            || (p[0].y - p[1].y).abs() > 0.001
            || (p[0].scale_x - p[1].scale_x).abs() > 0.001
            || (p[0].scale_y - p[1].scale_y).abs() > 0.001
            || (p[0].rotation - p[1].rotation).abs() > 0.01
            || p[0].flip != p[1].flip
    });
    if moved {
        actor.motion = Some(MotionPath::new(keys));
    }
    Some(actor)
}

/// An animated overlay such as snow or a fade.
fn effect_from_xml(node: &XmlNode, offset: (f32, f32)) -> Option<EffectObject> {
    let art = node.child("effect")?.attr("id").unwrap_or("");
    let file = match node.child_text("file") {
        Some(file) if !file.is_empty() => file.to_string(),
        _ if art.is_empty() => return None,
        _ => format!("{}.{art}", node.attr("themecode").unwrap_or("common")),
    };
    let number = |name: &str, fallback: f32| {
        num_at(&nums(node.child_text(name).unwrap_or("")), 0, fallback)
    };
    let mut x = number("x", offset.0) - offset.0;
    let mut y = number("y", offset.1) - offset.1;
    let mut scale = number("xscale", 1.0);
    if art == "black_all.swf" {
        // The classic player enlarged this one so it covers the whole screen.
        (x, y, scale) = (x - 2.0, y - 2.0, 1.2);
    }
    // First and last frame, counted from one. Both zero means the whole scene.
    let (first, last) = (number("st", 0.0), number("et", 0.0));
    let (start, duration) = if first <= 0.0 && last <= 0.0 {
        (0.0, 0.0)
    } else {
        let start = (first - 1.0).max(0.0);
        // Half a frame short of the next one, so it is gone by then.
        let shown = (last - start - 0.5).max(0.0);
        (start / super::LEGACY_FPS, shown / super::LEGACY_FPS)
    };
    let id = node.attr("id").unwrap_or("").to_string();
    Some(EffectObject {
        id: if id.is_empty() { zapper_core::new_id("effect") } else { id },
        name: asset_name(&file),
        asset_id: file,
        x,
        y,
        scale,
        rotation: 0.0,
        opacity: 1.0,
        layer: node.attr("index").and_then(|s| s.parse().ok()).unwrap_or(50),
        start,
        duration,
        hidden: false,
        locked: false,
        inside_camera: false,
    })
}

/// An effect the classic player drew with code, such as the earthquake.
fn scripted_effect(node: &XmlNode) -> Option<EffectObject> {
    let effect = node.child("effect")?;
    let kind = match effect.attr("type")? {
        "EARTHQUAKE" => ScriptedEffect::Earthquake,
        "HOVERING" => ScriptedEffect::Hovering,
        "BUMPYRIDE" => ScriptedEffect::BumpyRide,
        "UPSIDEDOWN" => ScriptedEffect::UpsideDown,
        "GRAYSCALE" => ScriptedEffect::Grayscale,
        "SEPIA" => ScriptedEffect::Sepia,
        "DRA" => ScriptedEffect::DoubleRedAlert,
        "FIREWORK" => ScriptedEffect::Firework,
        "FIRESPRING" => ScriptedEffect::FireSpring,
        "FADING" if effect.attr("isIn") == Some("true") => ScriptedEffect::FadeIn,
        "FADING" => ScriptedEffect::FadeOut,
        _ => return None,
    };
    let frame = |name: &str| num_at(&nums(node.child_text(name).unwrap_or("")), 0, 0.0);
    // First and last frame, counted from zero. Both zero means the whole scene.
    let (first, last) = (frame("st").max(0.0), frame("et").max(0.0));
    let (start, duration) = if first == 0.0 && last == 0.0 {
        (0.0, 0.0)
    } else {
        let shown = (last - first).max(0.0) + 0.5;
        (first / super::LEGACY_FPS, shown / super::LEGACY_FPS)
    };
    let id = node.attr("id").unwrap_or("").to_string();
    Some(EffectObject {
        id: if id.is_empty() { zapper_core::new_id("effect") } else { id },
        asset_id: kind.id().into(),
        name: kind.name().into(),
        x: 0.0,
        y: 0.0,
        scale: 1.0,
        rotation: 0.0,
        opacity: 1.0,
        layer: node.attr("index").and_then(|s| s.parse().ok()).unwrap_or(50),
        start,
        duration,
        hidden: false,
        locked: false,
        inside_camera: false,
    })
}

/// `custom.msp_toilet_door.toilet_door_close.swf` → `Toilet Door Close`.
fn asset_name(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    crate::catalog::prettify(stem.rsplit('.').next().unwrap_or(stem))
}

fn prop_from_xml(node: &XmlNode, window: MotionWindow, offset: (f32, f32)) -> PropObject {
    let file = node.child_text("file").unwrap_or("").to_string();
    let (ox, oy) = offset;
    let xs = nums(node.child_text("x").unwrap_or("275"));
    let ys = nums(node.child_text("y").unwrap_or("300"));
    let sx = nums(node.child_text("xscale").unwrap_or("1"));
    let sy = nums(node.child_text("yscale").unwrap_or("1"));
    let rots = nums(node.child_text("rotation").unwrap_or("0"));
    let faces = nums(node.child_text("face").unwrap_or("1"));
    let id = node.attr("id").unwrap_or("").to_string();
    let raw_x = |i: usize| num_at(&xs, i, 275.0 + ox);
    let raw_y = |i: usize| num_at(&ys, i, 300.0 + oy);
    let mut prop = PropObject {
        id: if id.is_empty() { zapper_core::new_id("prop") } else { id.clone() },
        name: asset_name(&file),
        asset_id: file,
        x: raw_x(0) - ox,
        y: raw_y(0) - oy,
        scale_x: num_at(&sx, 0, 1.0),
        scale_y: num_at(&sy, 0, 1.0),
        rotation: num_at(&rots, 0, 0.0),
        flip: num_at(&faces, 0, 1.0) < 0.0,
        opacity: 1.0,
        layer: node.attr("index").and_then(|s| s.parse().ok()).unwrap_or(1),
        start: 0.0,
        duration: 0.0,
        hidden: false,
        locked: false,
        colors: BTreeMap::new(),
        motion: None,
        attached: node.attr("attached") == Some("Y"),
        speed: 1.0,
        enter: None,
        exit: None,
    };
    for c in node.children_named("color") {
        if let (Some(role), Some(hex)) = (c.attr("r"), legacy_color(c.text_trim())) {
            prop.colors.insert(role.to_string(), hex);
        }
    }
    let keys = motion_keys(node, &xs, &ys, &sx, &sy, &rots, prop.flip, window, offset);
    if keys.len() >= 2 {
        prop.motion = Some(MotionPath::new(keys));
    }
    prop
}

/// Build sampled motion keys for an object, or nothing if it stands still.
///
/// Curved paths are baked to one key per frame so the rest of Zapper only ever
/// has to interpolate straight segments.
#[allow(clippy::too_many_arguments)]
fn motion_keys(
    node: &XmlNode,
    xs: &[f32],
    ys: &[f32],
    scale_x: &[f32],
    scale_y: &[f32],
    rotations: &[f32],
    flip: bool,
    window: MotionWindow,
    (ox, oy): (f32, f32),
) -> Vec<MotionPoint> {
    let n = xs.len().max(ys.len());
    if n < 2 {
        return Vec::new();
    }
    let point = |i: usize| (num_at(xs, i, 275.0 + ox) - ox, num_at(ys, i, 300.0 + oy) - oy);
    let (t0, t1) = window.seconds();
    let between = |v: &[f32], d: f32, u: f32| {
        let (a, b) = (num_at(v, 0, d), num_at(v, 1, d));
        a + (b - a) * u
    };
    let key = |u: f32, (x, y): (f32, f32), rotation: f32, flip: bool| MotionPoint {
        t: t0 + (t1 - t0) * u,
        x,
        y,
        scale_x: between(scale_x, 1.0, u),
        scale_y: between(scale_y, 1.0, u),
        rotation,
        flip,
        ..MotionPoint::default()
    };

    let points: Vec<(f32, f32)> = (0..n).map(point).collect();
    let Some(spline) = Spline::new(&points, 0.3) else {
        // Two points: a straight slide that keeps its starting direction.
        return (0..2)
            .map(|i| {
                let u = i as f32;
                key(u, points[i], between(rotations, 0.0, u), flip)
            })
            .collect();
    };

    let motion = node.child("assetMotion");
    let constant = motion.and_then(|m| m.attr("ver")) == Some("2");
    let oriented = motion.and_then(|m| m.attr("pathOriented")) == Some("1");
    let dx = |u: f32| spline.at(u + 0.01, constant).0 - spline.at(u - 0.01, constant).0;
    let initial_dx = dx(0.0);
    let forward = if points[1].0 > points[0].0 { 1.0 } else { -1.0 };
    let angle = |u: f32| {
        let (a, b) = (spline.at(u - 0.01, constant), spline.at(u + 0.01, constant));
        (forward * (b.1 - a.1)).atan2(forward * (b.0 - a.0)).to_degrees()
    };
    let initial_angle = angle(0.0);
    let steps = (window.end - window.start).max(1);
    (0..=steps)
        .map(|i| {
            let u = i as f32 / steps as f32;
            let rotation = if oriented {
                num_at(rotations, 0, 0.0) + angle(u) - initial_angle
            } else {
                between(rotations, 0.0, u)
            };
            // Characters turn around when an unoriented path doubles back.
            let turned = !oriented && initial_dx * dx(u) < 0.0;
            key(u, spline.at(u, constant), rotation, flip != turned)
        })
        .collect()
}

/// Keep an action running across a scene cut, as the original player does.
///
/// A character continues when the next scene has the same character doing the
/// same action, facing the same way, starting within a pixel of where they
/// finished.
fn continue_actions(scenes: &mut [Scene]) {
    for i in 1..scenes.len() {
        let (before, after) = scenes.split_at_mut(i);
        let (prev, next) = (&before[i - 1], &mut after[0]);
        let mut taken = vec![false; next.actors.len()];
        for actor in &prev.actors {
            let end = actor.transform_at(prev.duration, prev.duration);
            let found = next.actors.iter().enumerate().position(|(j, a)| {
                let start = a.transform_at(0.0, next.duration);
                !taken[j]
                    && a.character_id == actor.character_id
                    && a.cues[0].action_id == actor.cues[0].action_id
                    && a.flip == actor.flip
                    && (start.0 - end.0).hypot(start.1 - end.1) <= 1.0
            });
            if let Some(j) = found {
                taken[j] = true;
                next.actors[j].cues[0].phase = actor.cues[0].phase + prev.duration;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse_xml;

    fn project(scenes: &str) -> Project {
        let film = parse_xml(&format!("<film isWide=\"1\">{scenes}</film>")).unwrap();
        let cast = BTreeMap::from([("7".to_string(), ("char_7".to_string(), true))]);
        let mut warnings = Vec::new();
        let p = project_from_film(&film, &[], &cast, "custom", &mut warnings).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        p
    }

    fn actor(action: &str, x: &str) -> String {
        format!("<char id=\"A\" index=\"1\"><action face=\"1\">ugc.7.{action}.xml</action><x>{x}</x><y>200</y><xscale>1</xscale><yscale>1</yscale><rotation>0</rotation></char>")
    }

    #[test]
    fn movement_is_linear_and_ends_on_the_last_frame() {
        let p = project(&format!(
            "<scene id=\"S\" adelay=\"49\">{}</scene>",
            actor("walk", "147,347")
        ));
        let x = |t: f32| p.scenes[0].actors[0].transform_at(t, p.scenes[0].duration).0;
        assert!((x(0.0) - 100.0).abs() < 0.01);
        assert!((x(1.0) - 200.0).abs() < 0.01, "halfway at 1s, got {}", x(1.0));
        assert!((x(2.0) - 300.0).abs() < 0.01);
    }

    #[test]
    fn ready_made_characters_join_the_cast() {
        let film = parse_xml(
            r#"<film><scene id="S" adelay="48"><char id="B"><action face="-1">ben10.ben10_char.walk.swf</action><x>200</x><y>200</y><head><file>ben10.ben10_char.head.head_happy.swf</file></head></char></scene></film>"#,
        )
        .unwrap();
        let mut warnings = Vec::new();
        let p = project_from_film(&film, &[], &BTreeMap::new(), "ben10", &mut warnings).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let actor = &p.scenes[0].actors[0];
        assert_eq!(actor.cues[0].action_id, "walk");
        assert_eq!(actor.cues[0].facial_id.as_deref(), Some("head_happy"));
        assert!(actor.flip);
        let ch = p.character(&actor.character_id).unwrap();
        assert_eq!(ch.prebuilt_id.as_deref(), Some("ben10_char"));
    }

    /// The original saved a worn prop as `<wear>` inside the character, and
    /// one in the hand as `<prop>`.
    #[test]
    fn worn_and_held_props_are_read() {
        let film = parse_xml(
            r#"<film><scene id="S" adelay="48"><char id="B"><action face="1">ben10.ben10_char.stand.swf</action><x>200</x><y>200</y><prop id="P"><file>custom.cc_book.swf</file></prop><wear id="W"><file>custom.cc_crown.swf</file></wear></char><char id="C"><action face="1">ben10.ben10_char.stand.swf</action><x>300</x><y>200</y></char></scene></film>"#,
        )
        .unwrap();
        let mut warnings = Vec::new();
        let p = project_from_film(&film, &[], &BTreeMap::new(), "ben10", &mut warnings).unwrap();
        let [a, b] = p.scenes[0].actors.as_slice() else { panic!("two characters") };
        assert_eq!(a.held.as_deref(), Some("custom.cc_book.swf"));
        assert_eq!(a.worn.as_deref(), Some("custom.cc_crown.swf"));
        assert_eq!((b.held.as_deref(), b.worn.as_deref()), (None, None));
    }

    #[test]
    fn same_action_continues_across_a_cut() {
        let p = project(&format!(
            "<scene id=\"a\" index=\"0\" adelay=\"30\">{}</scene><scene id=\"b\" index=\"1\" adelay=\"30\">{}</scene><scene id=\"c\" index=\"2\" adelay=\"30\">{}</scene><scene id=\"d\" index=\"3\" adelay=\"30\">{}</scene>",
            actor("dance", "100"),
            actor("dance", "100"),
            actor("dance", "180"),
            actor("sit", "180"),
        ));
        let phase = |i: usize| p.scenes[i].actors[0].cues[0].phase;
        assert_eq!(phase(0), 0.0);
        assert_eq!(phase(1), 30.0 / 24.0);
        assert_eq!(phase(2), 0.0, "moved, so it restarts");
        assert_eq!(phase(3), 0.0, "different action");
    }

    #[test]
    fn artwork_effects_are_imported_next_to_the_camera() {
        let film = parse_xml(
            r#"<film><scene id="S" index="0" adelay="96">
            <effectAsset id="E0" themecode="common" index="9"><effect x="0" y="0" w="275" h="155" type="ZOOM" isCut="true"/><x>47</x><y>24</y><width>275</width><height>177</height></effectAsset>
            <effectAsset id="E1" themecode="common" index="5"><effect id="snow.swf" type="ANIME"/><file>common.snow.swf</file><x>57</x><y>34</y><xscale>1.5</xscale><yscale>1.5</yscale><st>25</st><et>48</et></effectAsset>
            <effectAsset id="E2" themecode="common" index="6"><effect id="fade_in.swf" type="ANIME"/><x>47</x><y>24</y><st>0</st><et>0</et></effectAsset>
            <effectAsset id="E3" themecode="common" index="7"><effect id="earthquake" type="EARTHQUAKE"/></effectAsset>
            </scene></film>"#,
        )
        .unwrap();
        let mut warnings = Vec::new();
        let p = project_from_film(&film, &[], &BTreeMap::new(), "custom", &mut warnings).unwrap();
        let s = &p.scenes[0];
        assert!(s.camera.zoom > 1.5, "the camera shot is kept");
        let [snow, fade, quake] = s.effects.as_slice() else {
            panic!("{:?}", s.effects)
        };
        assert_eq!(snow.asset_id, "common.snow.swf");
        assert_eq!((snow.x, snow.y, snow.scale, snow.layer), (10.0, 10.0, 1.5, 5));
        // Frames 25 to 48, counted from one.
        assert!(!snow.visible_at(23.0 / 24.0, 4.0) && snow.visible_at(24.0 / 24.0, 4.0));
        assert!(snow.visible_at(47.0 / 24.0, 4.0) && !snow.visible_at(48.0 / 24.0, 4.0));
        assert_eq!(fade.asset_id, "common.fade_in.swf");
        assert_eq!((fade.start, fade.end(4.0)), (0.0, 4.0));
        assert_eq!(quake.scripted(), Some(ScriptedEffect::Earthquake));
        assert!(!quake.inside_camera, "it shakes the finished picture");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn scripted_effects_keep_their_frames_and_nesting() {
        let film = parse_xml(
            r#"<film><scene id="S" index="0" adelay="96">
            <effectAsset id="E1" index="4"><effect id="earthquake" type="EARTHQUAKE"/><st>10</st><et>20</et></effectAsset>
            <effectAsset id="E0" index="9"><effect x="0" y="0" w="275" h="155" type="ZOOM" isCut="true"/><x>47</x><y>24</y><width>275</width><height>177</height></effectAsset>
            <effectAsset id="E2" index="5"><effect id="fadeInEx" type="FADING" isIn="true" isOut="false"/></effectAsset>
            <effectAsset id="E3" index="6"><effect id="odd" type="SOMETHING_ELSE"/></effectAsset>
            </scene></film>"#,
        )
        .unwrap();
        let mut warnings = Vec::new();
        let p = project_from_film(&film, &[], &BTreeMap::new(), "custom", &mut warnings).unwrap();
        let [quake, fade] = p.scenes[0].effects.as_slice() else {
            panic!("{:?}", p.scenes[0].effects)
        };
        assert!(quake.inside_camera && !fade.inside_camera);
        let shown = |f: f32| quake.visible_at(f / 24.0, 4.0);
        assert!(!shown(9.0) && shown(10.0) && shown(20.0) && !shown(21.0));
        assert_eq!(fade.scripted(), Some(ScriptedEffect::FadeIn));
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    #[test]
    fn characters_can_grow_unevenly() {
        let p = project(
            r#"<scene id="S" adelay="49"><char id="A" index="1"><action face="1">ugc.7.dance.xml</action><x>100,100</x><y>200,200</y><xscale>1,4</xscale><yscale>1,2</yscale><rotation>0,0</rotation></char></scene>"#,
        );
        let (_, _, w, h, _, _) = p.scenes[0].actors[0].transform_at(1.0, p.scenes[0].duration);
        assert!((w - 2.5).abs() < 0.01 && (h - 1.5).abs() < 0.01, "{w} x {h}");
    }

    #[test]
    fn imported_things_get_readable_names() {
        let film = parse_xml(
            r#"<film><scene id="S" index="0" adelay="48"><prop id="PROP11"><file>custom.msp_toilet_door.toilet_door_close.swf</file><x>100</x><y>100</y></prop><char id="AVATOR7"><action face="-1">ben10.ben10_char.walk.swf</action><x>200</x><y>200</y></char></scene></film>"#,
        )
        .unwrap();
        let p = project_from_film(&film, &[], &BTreeMap::new(), "ben10", &mut Vec::new()).unwrap();
        let s = &p.scenes[0];
        assert_eq!(s.name, "Scene 1");
        assert_eq!(s.props[0].name, "Toilet Door Close");
        assert_eq!(s.actors[0].name, p.cast[0].name);
    }
}
