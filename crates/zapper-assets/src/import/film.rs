//! Film XML (`movie.xml`) to Zapper project conversion.

use std::collections::BTreeMap;

use anyhow::Result;
use zapper_core::{
    ActionCue, Actor, Character, MotionPath, MotionPoint, Project, PropObject, Scene,
    SceneBackground,
};

use super::{legacy_color, num_at, nums};
use crate::xml::XmlNode;

mod camera;
mod sound;

pub use camera::{bubble_from_asset, camera_from_effect};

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
    sound::attach_sounds(film, &mut project, warnings);
    Ok(project)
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
        name: format!("Scene {}", node.attr("index").unwrap_or("0")),
        duration,
        ..Default::default()
    };
    if scene.id.is_empty() {
        scene.id = zapper_core::new_id("scene");
    }

    if let Some(bg) = node.child("bg") {
        let mut background = SceneBackground {
            name: bg.attr("id").unwrap_or("").to_string(),
            file: bg.child_text("file").map(|s| s.to_string()),
            color: node.attr("color").and_then(legacy_color),
            ..Default::default()
        };
        for c in bg.children_named("color") {
            if let (Some(role), Some(hex)) = (c.attr("r"), legacy_color(c.text_trim())) {
                background.colors.insert(role.to_string(), hex);
            }
        }
        scene.background = Some(background);
    }

    if let Some(ea) = node.child("effectAsset") {
        if let Some(cam) = camera_from_effect(ea, wide, duration) {
            scene.camera = cam;
        }
    }

    for c in node.children_named("char") {
        if let Some(actor) = actor_from_xml(c, char_by_ugc, duration, offset, warnings) {
            scene.actors.push(actor);
        }
    }
    for p in node.children_named("prop") {
        scene.props.push(prop_from_xml(p, duration, offset));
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

fn actor_from_xml(
    node: &XmlNode,
    char_by_ugc: &BTreeMap<String, (String, bool)>,
    duration: f32,
    offset: (f32, f32),
    warnings: &mut Vec<String>,
) -> Option<Actor> {
    let action_node = node.child("action")?;
    let (ugc_id, action) = action_ref(action_node.text_trim())?;
    let (character_id, faces_left) = char_by_ugc.get(&ugc_id)?.clone();
    let id = node.attr("id").unwrap_or("").to_string();
    let (ox, oy) = offset;

    let xs = nums(node.child_text("x").unwrap_or("275"));
    let ys = nums(node.child_text("y").unwrap_or("300"));
    let scales = nums(node.child_text("xscale").unwrap_or("1"));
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
        }],
        speech: Vec::new(),
        hidden: false,
        // Legacy movies position the character clip's skeleton origin, not
        // its feet.
        anchor: zapper_core::ActorAnchor::Origin,
        motion: None,
    };

    if let Some(head) = node.child("head").and_then(|h| h.child_text("file")) {
        // ugc.<charid>.head.<facial>.xml
        if let Some(rest) = head.strip_prefix("ugc.") {
            if let Some((_, facial)) = rest.split_once(".head.") {
                actor.cues[0].facial_id =
                    Some(facial.trim_end_matches(".xml").to_string());
            }
        }
    }

    // Start/end (and optional intermediate) positions span the whole scene;
    // the camera pan is authored against the same interval.
    let n = xs.len().max(ys.len());
    if n >= 2 {
        let mut keys = Vec::with_capacity(n);
        for i in 0..n {
            keys.push(MotionPoint {
                t: duration * i as f32 / (n - 1) as f32,
                x: raw_x(i) - ox,
                y: raw_y(i) - oy,
                scale_x: num_at(&scales, i, actor.scale),
                scale_y: num_at(&scales, i, actor.scale),
                rotation: num_at(&rots, i, actor.rotation),
                flip: (num_at(&faces, i, 1.0) < 0.0) == faces_left,
            });
        }
        let moved = keys.windows(2).any(|p| {
            (p[0].x - p[1].x).abs() > 0.01
                || (p[0].y - p[1].y).abs() > 0.01
                || (p[0].scale_x - p[1].scale_x).abs() > 0.001
                || (p[0].rotation - p[1].rotation).abs() > 0.01
                || p[0].flip != p[1].flip
        });
        if moved {
            actor.motion = Some(MotionPath::new(keys));
        }
    }
    let _ = warnings;
    Some(actor)
}

fn prop_from_xml(node: &XmlNode, duration: f32, offset: (f32, f32)) -> PropObject {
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
        asset_id: file.clone(),
        name: id,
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
        colors: BTreeMap::new(),
        motion: None,
    };
    for c in node.children_named("color") {
        if let (Some(role), Some(hex)) = (c.attr("r"), legacy_color(c.text_trim())) {
            prop.colors.insert(role.to_string(), hex);
        }
    }
    let n = xs.len().max(ys.len());
    if n >= 2 {
        let keys: Vec<MotionPoint> = (0..n)
            .map(|i| MotionPoint {
                t: duration * i as f32 / (n - 1) as f32,
                x: raw_x(i) - ox,
                y: raw_y(i) - oy,
                scale_x: num_at(&sx, i, prop.scale_x),
                scale_y: num_at(&sy, i, prop.scale_y),
                rotation: num_at(&rots, i, prop.rotation),
                flip: num_at(&faces, i, 1.0) < 0.0,
            })
            .collect();
        prop.motion = Some(MotionPath::new(keys));
    }
    prop
}