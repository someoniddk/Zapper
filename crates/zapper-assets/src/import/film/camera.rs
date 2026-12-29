//! Camera shots (`effectAsset`) and hand-placed bubbles (`bubbleAsset`).

use zapper_core::{Bubble, BubbleKind, Camera, CameraKey};

use super::super::{legacy_color, num_at, nums};
use crate::fonts::Home;
use crate::xml::XmlNode;

const SCREEN_WIDTH: f32 = 550.0;
const SCREEN_X: f32 = 47.0;
const SCREEN_Y: f32 = 24.0;
const WIDE_Y: f32 = 46.0;

/// Convert the legacy camera crop rectangle into Zapper pan/zoom keys.
///
/// The serialized effect box sits in studio canvas coordinates; the outer
/// x/y/width/height lists hold the crop per keyframe (the box reserves space
/// for its label). The inner `<effect>` rect gives the start size. Pans
/// animate start->end across the scene; cuts hold the end framing from the
/// first frame.
pub fn camera_from_effect(ea: &XmlNode, wide: bool, duration: f32) -> Option<Camera> {
    let effect = ea.child("effect")?;
    if effect.attr("type") != Some("ZOOM") {
        return None;
    }
    let attr = |n: &str| effect.attr(n).and_then(|s| s.parse::<f32>().ok());
    let iw = attr("w").filter(|w| *w > 1.0)?;
    let ih = attr("h").filter(|h| *h > 1.0)?;
    let ix = attr("x").unwrap_or(0.0);
    let iy = attr("y").unwrap_or(0.0);
    let ox = nums(ea.child_text("x").unwrap_or("0"));
    let oy = nums(ea.child_text("y").unwrap_or("0"));
    let ow = nums(ea.child_text("width").unwrap_or("0"));
    let oh = nums(ea.child_text("height").unwrap_or("0"));
    if ox.is_empty() || oy.is_empty() {
        return None;
    }
    let screen_y = if wide { WIDE_Y } else { SCREEN_Y };
    let vh = if wide { 310.0 } else { 354.0 };
    let last = ox.len() - 1;
    let label0 = (ih - iw * vh / SCREEN_WIDTH) * 0.5;
    let frame = |i: usize| -> (f32, f32, f32, f32) {
        let w = num_at(&ow, i, iw).max(1.0);
        let h = w * vh / SCREEN_WIDTH;
        let label = (num_at(&oh, i, h + 2.0 * label0) - h) * 0.5;
        (
            num_at(&ox, i, 0.0) + ix - SCREEN_X,
            num_at(&oy, i, 0.0) + iy + label - screen_y,
            w,
            h,
        )
    };
    let key = |(x, y, w, h): (f32, f32, f32, f32), time: f32| -> CameraKey {
        let zoom = (SCREEN_WIDTH / w).clamp(0.05, 20.0);
        CameraKey {
            time,
            x: zoom * (SCREEN_WIDTH * 0.5 - x - w * 0.5),
            y: zoom * (vh * 0.5 - y - h * 0.5),
            zoom,
            rotation: 0.0,
        }
    };
    let is_pan = effect.attr("isPan") == Some("true");
    let keys = if is_pan && ox.len() >= 2 {
        vec![key(frame(0), 0.0), key(frame(last), super::whole_scene(duration).seconds().1)]
    } else {
        vec![key(frame(last), 0.0)]
    };
    Some(Camera {
        x: keys[0].x,
        y: keys[0].y,
        zoom: keys[0].zoom,
        rotation: 0.0,
        keys,
    })
}

/// Convert a `<bubbleAsset>` into a Zapper bubble. The outer x/y is the
/// anchor; the inner rect offsets the body from it. Tail coordinates share
/// the body's local space. `offset` converts studio stage coordinates into
/// screen-local project coordinates.
pub fn bubble_from_asset(
    node: &XmlNode,
    duration: f32,
    offset: (f32, f32),
) -> Option<Bubble> {
    let inner = node.child("bubble")?;
    let attr = |n: &str| inner.attr(n).and_then(|s| s.parse::<f32>().ok());
    let w = attr("w").filter(|w| *w > 4.0)?;
    let h = attr("h").filter(|h| *h > 4.0)?;
    let bx = attr("x").unwrap_or(0.0);
    let by = attr("y").unwrap_or(0.0);
    let ax = nums(node.child_text("x").unwrap_or("0"));
    let ay = nums(node.child_text("y").unwrap_or("0"));
    let x = num_at(&ax, 0, 0.0) + bx - offset.0;
    let y = num_at(&ay, 0, 0.0) + by - offset.1;

    let kind = match inner.attr("type").unwrap_or("RECTANGULAR") {
        "BOOM" => BubbleKind::Shout,
        "CLOUD" | "HEART" => BubbleKind::Thought,
        "ELLIPSE" => {
            if inner.attr("hasTail") == Some("0") {
                BubbleKind::Thought
            } else {
                BubbleKind::Speech
            }
        }
        "BLANK" => BubbleKind::Blank,
        _ => BubbleKind::Speech,
    };

    let body = inner.child("body");
    let color = body
        .and_then(|b| b.attr("rgb"))
        .and_then(legacy_color)
        .unwrap_or_else(|| "#FFFFFF".into());
    let outline = body
        .and_then(|b| b.attr("linergb"))
        .and_then(legacy_color)
        .unwrap_or_else(|| "#20242B".into());
    let text_node = inner.child("text");
    let text_color = text_node
        .and_then(|t| t.attr("rgb"))
        .and_then(legacy_color)
        .unwrap_or_else(|| "#20242B".into());
    let font_size = text_node
        .and_then(|t| t.attr("size"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(18.0);
    // The original showed Arial with a font of the computer; bubbles have their
    // own stand-in for it.
    let family = text_node.and_then(|t| t.attr("font")).map(str::trim).filter(|f| !matches!(*f, "" | "Arial"));
    let bold = text_node.is_some_and(|t| t.attr_bool("bold"));
    let text = text_node.map(|t| t.text.trim()).unwrap_or("").to_string();

    let tailx = body.and_then(|b| b.attr("tailx")).and_then(|s| s.parse::<f32>().ok());
    let taily = body.and_then(|b| b.attr("taily")).and_then(|s| s.parse::<f32>().ok());
    let (tail_x, tail_y) = match (tailx, taily) {
        (Some(tx), Some(ty)) => (tx - bx - w * 0.5, (ty - by - h).max(0.0)),
        _ => (0.0, 40.0),
    };

    let id = node.attr("id").unwrap_or("").to_string();
    Some(Bubble {
        id: if id.is_empty() { zapper_core::new_id("bubble") } else { id },
        kind,
        text,
        x,
        y,
        w,
        h,
        color,
        text_color,
        outline,
        font_size,
        font: family.map(|f| Home::Classic.id(f)).unwrap_or_default(),
        bold: bold || family.is_none(),
        start: 0.0,
        duration,
        tail_x,
        tail_y,
        layer: node.attr("index").and_then(|s| s.parse().ok()).unwrap_or(100),
        hidden: false,
        locked: false,
        enter: None,
        exit: None,
    })
}
