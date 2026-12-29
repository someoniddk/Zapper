//! Shared data model for Zapper.
//!
//! This crate is deliberately free of any rendering or asset-parsing code.
//! It describes projects, characters, themes, and the pure timeline maths that
//! the editor, renderer, and exporter share.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const PROJECT_VERSION: u32 = 1;
pub const STAGE_WIDTH: u32 = 550;
pub const STAGE_HEIGHT: u32 = 360;
pub const DEFAULT_FPS: u32 = 24;

pub type Color = [u8; 4];

/// The semantic color slots shared by the classic GoAnimate character system.
pub const COLOR_ROLES: &[(&str, &str, &str)] = &[
    ("ccSkinColor", "Skin", "#FFCE95"),
    ("ccEyeLib", "Eye lids", "#FFCE95"),
    ("ccEyeIris", "Iris", "#000000"),
    ("ccGlassesFrame", "Glasses frame", "#BE10B0"),
    ("ccGlassesLens", "Glasses lens", "#737373"),
    ("ccMouthLip", "Lips", "#891258"),
    ("ccMustache", "Mustache", "#000000"),
    ("ccBeard", "Beard", "#FFFFFF"),
    ("ccEyebrow", "Eyebrows", "#996633"),
    ("ccHairMajor", "Hair", "#996633"),
    ("ccHairMinor", "Hair highlight", "#640F0F"),
    ("ccUpperMain", "Top", "#993333"),
    ("ccUpperMinor", "Top detail", "#FFFFFF"),
    ("ccLowerMain", "Bottoms", "#CC9966"),
    ("ccLowerMinor", "Bottoms detail", "#FFFFFF"),
    ("ccDecMajor", "Face paint", "#FFFFFF"),
    ("ccDecMinor", "Face paint detail", "#000000"),
    ("ccBackMajor", "Back", "#000000"),
    ("ccBackMinor", "Back detail", "#000000"),
    ("ccHandMain", "Hands", "#FFCE95"),
    ("ccHandMinor", "Hands detail", "#000000"),
    ("ccFaceHairColor", "Facial hair", "#000000"),
    ("ccEarrings", "Earrings", "#FFD700"),
    ("ccColorA", "Theme color A", "#993333"),
    ("ccColorB", "Theme color B", "#336699"),
];

pub fn role_label(role: &str) -> &str {
    COLOR_ROLES
        .iter()
        .find(|(r, _, _)| *r == role)
        .map(|(_, label, _)| *label)
        .unwrap_or(role)
}

pub fn role_default(role: &str) -> Color {
    COLOR_ROLES
        .iter()
        .find(|(r, _, _)| *r == role)
        .and_then(|(_, _, hex)| parse_hex(hex))
        .unwrap_or([0, 0, 0, 255])
}

pub fn parse_hex(s: &str) -> Option<Color> {
    let s = s.trim().trim_start_matches("0x").trim_start_matches('#');
    match s.len() {
        6 => Some([
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
            255,
        ]),
        8 => Some([
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
            u8::from_str_radix(&s[6..8], 16).ok()?,
        ]),
        _ => None,
    }
}

pub fn color_hex(c: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn color_hex_alpha(c: Color) -> String {
    format!("#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3])
}

pub fn rgba(color: Color) -> [f32; 4] {
    [
        color[0] as f32 / 255.0,
        color[1] as f32 / 255.0,
        color[2] as f32 / 255.0,
        color[3] as f32 / 255.0,
    ]
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
        (a[3] as f32 + (b[3] as f32 - a[3] as f32) * t) as u8,
    ]
}

pub fn luminance(c: Color) -> f32 {
    0.2126 * c[0] as f32 / 255.0 + 0.7152 * c[1] as f32 / 255.0 + 0.0722 * c[2] as f32 / 255.0
}

/// Recolor one source color using a semantic slot while keeping the source
/// shading. Near-black pixels are treated as ink and left alone so outlines
/// stay crisp.
pub fn shade_to_role(src: Color, role: Color) -> Color {
    let l = luminance(src);
    if l < 0.08 {
        return src;
    }
    let base = rgb_to_hsl(role);
    let shade = (l / 0.72).clamp(0.15, 1.55);
    let lightness = (base.2 * shade).clamp(0.03, 0.97);
    let out = hsl_to_rgb(base.0, base.1, lightness);
    [out[0], out[1], out[2], src[3]]
}

pub fn rgb_to_hsl(c: Color) -> (f32, f32, f32) {
    let r = c[0] as f32 / 255.0;
    let g = c[1] as f32 / 255.0;
    let b = c[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    if (max - min).abs() < f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    if s <= 0.0 {
        let v = (l * 255.0).clamp(0.0, 255.0) as u8;
        return [v, v, v];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| -> u8 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).clamp(0.0, 255.0) as u8
    };
    [f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0)]
}

// ---------------------------------------------------------------------------
// Theme catalog
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AssetEntry {
    pub id: String,
    pub name: String,
    pub file: String,
    pub kind: AssetKind,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub duration_ms: Option<u32>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub composite: Option<CompositeBackground>,
    /// The theme authors marked this item as its default choice.
    #[serde(default)]
    pub is_default: bool,
    /// Sound subtype (`bgmusic`, `soundeffect`, ...); empty for other assets.
    #[serde(default)]
    pub subtype: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum AssetKind {
    #[default]
    Background,
    Prop,
    Sound,
    Bubble,
    Effect,
    Character,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct CompositeBackground {
    pub background: String,
    pub layers: Vec<CompositeLayer>,
    /// Recoloring of the backdrop itself.
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompositeLayer {
    pub file: String,
    pub index: i32,
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    pub face: i32,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ColorChoice {
    pub role: String,
    pub placeholder: Option<String>,
    pub component: String,
    pub parent_role: Option<String>,
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ComponentState {
    pub id: String,
    pub file: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ComponentDef {
    pub category: String,
    pub id: String,
    pub name: String,
    pub states: Vec<ComponentState>,
    pub display_order: i32,
    pub thumb: Option<String>,
    /// Folder-per-component layout (`hair/008/default.swf`) vs flat
    /// (`GoUpper/001.swf`).
    #[serde(default = "default_true")]
    pub nested: bool,
    /// Body shapes it is made for; empty when it suits all.
    #[serde(default)]
    pub shapes: Vec<String>,
}

pub fn default_true() -> bool {
    true
}

impl ComponentDef {
    pub fn state_file(&self, state: &str) -> Option<&str> {
        self.states
            .iter()
            .find(|s| s.id == state)
            .or_else(|| self.states.iter().find(|s| s.id == "default"))
            .map(|s| s.file.as_str())
    }

    pub fn state_ids(&self) -> impl Iterator<Item = &str> {
        self.states.iter().map(|s| s.id.as_str())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Selection {
    pub category: String,
    pub state: Option<String>,
    pub facial: Option<String>,
    pub asset: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ActionDef {
    pub id: String,
    pub name: String,
    pub looped: bool,
    pub total_frames: u32,
    pub is_motion: bool,
    pub category: String,
    pub facial: Option<String>,
    pub selections: Vec<Selection>,
    pub props: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl ActionDef {
    pub fn selection_state(&self, category: &str) -> Option<&str> {
        self.selections
            .iter()
            .find(|s| s.category == category)
            .and_then(|s| s.state.as_deref())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct FacialDef {
    pub id: String,
    pub name: String,
    pub selections: Vec<(String, String)>,
}

impl FacialDef {
    pub fn state(&self, category: &str) -> Option<&str> {
        self.selections
            .iter()
            .find(|(c, _)| c == category)
            .map(|(_, s)| s.as_str())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct BodyShape {
    pub id: String,
    pub name: String,
    pub default_action: String,
    pub default_motion: String,
    pub tag: String,
    pub thumb: Option<String>,
    pub colors: BTreeMap<String, String>,
    pub components: BTreeMap<String, String>,
    /// The parts of this shape's ready-made character, placed as designed.
    pub parts: BTreeMap<String, PartChoice>,
    #[serde(default)]
    pub figure: Figure,
    pub actions: Vec<ActionDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct PrebuiltAction {
    pub id: String,
    pub name: String,
    pub file: String,
    pub looped: bool,
    pub total_frames: u32,
    /// Optional category name from the legacy theme XML ("Emotion", ...).
    #[serde(default)]
    pub category: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct PrebuiltCharacter {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub thumb: Option<String>,
    pub default_action: String,
    pub motion: String,
    pub facing: String,
    pub actions: Vec<PrebuiltAction>,
    /// Head/facial clips stored in the character's `head/` folder.
    #[serde(default)]
    pub facials: Vec<PrebuiltAction>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ThemeCatalog {
    pub id: String,
    pub name: String,
    pub cc_theme: Option<String>,
    pub colors: Vec<ColorChoice>,
    pub bodyshapes: Vec<BodyShape>,
    pub actions: Vec<ActionDef>,
    pub facials: Vec<FacialDef>,
    pub components: Vec<ComponentDef>,
    pub prebuilt: Vec<PrebuiltCharacter>,
    pub backgrounds: Vec<AssetEntry>,
    pub props: Vec<AssetEntry>,
    pub sounds: Vec<AssetEntry>,
    pub bubbles: Vec<AssetEntry>,
    pub effects: Vec<AssetEntry>,
    pub composites: Vec<AssetEntry>,
    pub character_folders: Vec<String>,
}

impl ThemeCatalog {
    pub fn color(&self, role: &str) -> Option<&ColorChoice> {
        self.colors.iter().find(|c| c.role == role)
    }

    pub fn placeholder_map(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for c in &self.colors {
            if let Some(ph) = &c.placeholder {
                if let Some(hex) = parse_hex(ph) {
                    out.insert(color_hex(hex), c.role.clone());
                }
            }
        }
        out
    }

    pub fn bodyshape(&self, id: &str) -> Option<&BodyShape> {
        self.bodyshapes.iter().find(|b| b.id == id)
    }

    pub fn action_for(&self, bodyshape: Option<&str>, id: &str) -> Option<&ActionDef> {
        if let Some(bs) = bodyshape.and_then(|b| self.bodyshape(b)) {
            if let Some(a) = bs.actions.iter().find(|a| a.id == id) {
                return Some(a);
            }
        }
        self.actions.iter().find(|a| a.id == id)
    }

    pub fn actions_for(&self, bodyshape: Option<&str>) -> Vec<ActionDef> {
        let mut out = Vec::new();
        if let Some(bs) = bodyshape.and_then(|b| self.bodyshape(b)) {
            for a in &bs.actions {
                if !a.id.is_empty() && !out.iter().any(|x: &ActionDef| x.id == a.id) {
                    out.push(a.clone());
                }
            }
        }
        // The shared list comes from one of the shapes and names actions that
        // others do not have.
        if out.is_empty() {
            out = self.actions.clone();
        }
        out
    }

    pub fn facial(&self, id: &str) -> Option<&FacialDef> {
        self.facials.iter().find(|f| f.id == id)
    }

    pub fn component(&self, category: &str, id: &str) -> Option<&ComponentDef> {
        self.components
            .iter()
            .find(|c| c.category == category && c.id == id)
    }

    pub fn components_in(&self, category: &str) -> Vec<&ComponentDef> {
        self.components
            .iter()
            .filter(|c| c.category == category)
            .collect()
    }

    pub fn prebuilt(&self, id: &str) -> Option<&PrebuiltCharacter> {
        self.prebuilt.iter().find(|c| c.id == id)
    }
}

// ---------------------------------------------------------------------------
// Characters
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum CharacterKind {
    #[default]
    Modular,
    Prebuilt,
    Imported,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PartChoice {
    pub id: String,
    #[serde(default = "default_state")]
    pub state: String,
    /// Offset from the component's authored position in head-local space.
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default = "default_one")]
    pub scale_x: f32,
    #[serde(default = "default_one")]
    pub scale_y: f32,
    #[serde(default)]
    pub rotation: f32,
    /// Pair components (`eye`, `eyebrow`, `glasses`) pull their two halves
    /// apart by this many pixels (left plus half, right minus half).
    #[serde(default)]
    pub offset: f32,
    /// Colours that belong to this part alone, by role. Face decorations use
    /// them, since a face can wear the same one twice in different colours.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
}

/// Proportions of a modular character: the sizes of the whole body and of the
/// head on it, and how far the head is moved from the neck.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Figure {
    pub body: (f32, f32),
    pub head: (f32, f32),
    pub head_at: (f32, f32),
}

impl Default for Figure {
    fn default() -> Self {
        Self {
            body: (1.0, 1.0),
            head: (1.0, 1.0),
            head_at: (0.0, 0.0),
        }
    }
}

impl Default for PartChoice {
    fn default() -> Self {
        Self {
            id: String::new(),
            state: default_state(),
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            offset: 0.0,
            colors: BTreeMap::new(),
        }
    }
}

fn default_state() -> String {
    "default".to_string()
}

pub fn default_one() -> f32 {
    1.0
}

/// How an object goes from one keyframe to the next.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Ease {
    /// At the same speed all the way.
    #[default]
    Steady,
    /// Starts slowly and ends slowly.
    Smooth,
    /// Starts slowly.
    SpeedUp,
    /// Ends slowly.
    SlowDown,
    /// Stays put, then jumps to the next keyframe.
    Jump,
}

impl Ease {
    pub const ALL: [Ease; 5] = [Self::Steady, Self::Smooth, Self::SpeedUp, Self::SlowDown, Self::Jump];

    pub fn name(self) -> &'static str {
        match self {
            Self::Steady => "Steady",
            Self::Smooth => "Smooth",
            Self::SpeedUp => "Speed up",
            Self::SlowDown => "Slow down",
            Self::Jump => "Jump",
        }
    }

    /// How far along the way the object is, 0 to 1, after `u` of the time.
    pub fn shape(self, u: f32) -> f32 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Self::Steady => u,
            Self::Smooth => u * u * (3.0 - 2.0 * u),
            Self::SpeedUp => u * u,
            Self::SlowDown => 1.0 - (1.0 - u) * (1.0 - u),
            Self::Jump => {
                if u >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    pub fn is_steady(&self) -> bool {
        *self == Self::Steady
    }
}

/// One key on an actor/prop motion path. Times are seconds: for a character
/// from when it appears, for a prop from the start of the scene.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct MotionPoint {
    pub t: f32,
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    pub flip: bool,
    /// How visible, 0 to 1, together with the object's own opacity.
    #[serde(default = "default_one", skip_serializing_if = "is_one")]
    pub opacity: f32,
    /// How it moves on to the next key.
    #[serde(default, skip_serializing_if = "Ease::is_steady")]
    pub ease: Ease,
}

impl Default for MotionPoint {
    fn default() -> Self {
        Self {
            t: 0.0,
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            flip: false,
            opacity: 1.0,
            ease: Ease::Steady,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct MotionPath {
    #[serde(default)]
    pub keys: Vec<MotionPoint>,
}

impl MotionPath {
    pub fn new(keys: Vec<MotionPoint>) -> Self {
        let mut keys = keys;
        keys.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
        Self { keys }
    }

    pub fn sample(&self, t: f32) -> Option<MotionPoint> {
        if self.keys.is_empty() {
            return None;
        }
        if self.keys.len() == 1 || t <= self.keys[0].t {
            return Some(self.keys[0]);
        }
        let last = self.keys[self.keys.len() - 1];
        if t >= last.t {
            return Some(last);
        }
        for pair in self.keys.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if t >= a.t && t <= b.t {
                let span = (b.t - a.t).max(0.0001);
                let raw = ((t - a.t) / span).clamp(0.0, 1.0);
                let u = a.ease.shape(raw);
                let flip = match a.ease {
                    Ease::Jump => if u < 1.0 { a.flip } else { b.flip },
                    _ => if raw < 0.5 { a.flip } else { b.flip },
                };
                return Some(MotionPoint {
                    t,
                    x: a.x + (b.x - a.x) * u,
                    y: a.y + (b.y - a.y) * u,
                    scale_x: a.scale_x + (b.scale_x - a.scale_x) * u,
                    scale_y: a.scale_y + (b.scale_y - a.scale_y) * u,
                    rotation: a.rotation + (b.rotation - a.rotation) * u,
                    flip,
                    opacity: a.opacity + (b.opacity - a.opacity) * u,
                    ease: a.ease,
                });
            }
        }
        Some(last)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct Character {
    pub id: String,
    pub name: String,
    pub theme_id: String,
    pub kind: CharacterKind,
    #[serde(default)]
    pub bodyshape: String,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub parts: BTreeMap<String, PartChoice>,
    #[serde(default)]
    pub figure: Figure,
    #[serde(default)]
    pub prebuilt_id: Option<String>,
    #[serde(default)]
    pub thumb: Option<String>,
}

impl Character {
    pub fn color(&self, role: &str) -> Color {
        self.colors
            .get(role)
            .and_then(|s| parse_hex(s))
            .unwrap_or_else(|| role_default(role))
    }

    pub fn part_id(&self, category: &str) -> Option<&str> {
        self.parts.get(category).map(|p| p.id.as_str())
    }

    pub fn part_state(&self, category: &str) -> Option<&str> {
        self.parts.get(category).map(|p| p.state.as_str())
    }

    /// Build a fresh character from a bodyshape's default character.
    pub fn from_bodyshape(
        catalog: &ThemeCatalog,
        bodyshape: &BodyShape,
        id: impl Into<String>,
        name: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            theme_id: catalog.id.clone(),
            kind: CharacterKind::Modular,
            bodyshape: bodyshape.id.clone(),
            // Colours the design does not choose stay as the artist drew them.
            colors: bodyshape.colors.clone(),
            parts: bodyshape.parts.clone(),
            figure: bodyshape.figure,
            prebuilt_id: None,
            thumb: bodyshape.thumb.clone(),
        }
    }

    pub fn from_prebuilt(
        catalog: &ThemeCatalog,
        p: &PrebuiltCharacter,
        id: impl Into<String>,
        name: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            theme_id: catalog.id.clone(),
            kind: CharacterKind::Prebuilt,
            bodyshape: String::new(),
            colors: BTreeMap::new(),
            parts: BTreeMap::new(),
            figure: Figure::default(),
            prebuilt_id: Some(p.id.clone()),
            thumb: p.thumb.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Project model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub id: String,
    pub title: String,
    pub theme_id: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub scenes: Vec<Scene>,
    pub cast: Vec<Character>,
    #[serde(default)]
    pub assets_root: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub modified_at: String,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            version: PROJECT_VERSION,
            id: new_id("proj"),
            title: "Untitled video".into(),
            theme_id: "custom".into(),
            width: STAGE_WIDTH,
            height: STAGE_HEIGHT,
            fps: DEFAULT_FPS,
            scenes: vec![Scene::default()],
            cast: Vec::new(),
            assets_root: None,
            created_at: now_string(),
            modified_at: now_string(),
        }
    }
}

impl Project {
    pub fn duration(&self) -> f32 {
        self.scenes.iter().map(|s| s.duration).sum()
    }

    pub fn scene_start(&self, scene: usize) -> f32 {
        self.scenes.iter().take(scene).map(|s| s.duration).sum()
    }

    /// Locate the scene that contains `t`, returning its index and the local
    /// (scene-relative) time. Times outside the project clamp to the first or
    /// last scene so previews and exports never render a blank frame by
    /// accident.
    pub fn scene_at(&self, t: f32) -> Option<(usize, f32)> {
        if self.scenes.is_empty() {
            return None;
        }
        let mut acc = 0.0;
        for (i, scene) in self.scenes.iter().enumerate() {
            let end = acc + scene.duration.max(0.0);
            if t < end || i + 1 == self.scenes.len() {
                return Some((i, (t - acc).max(0.0)));
            }
            acc = end;
        }
        Some((self.scenes.len() - 1, 0.0))
    }

    /// Bring a project saved by an older version up to date.
    pub fn upgrade(&mut self) {
        let height = self.height;
        for scene in &mut self.scenes {
            scene.furnish(height);
        }
    }

    pub fn character(&self, id: &str) -> Option<&Character> {
        self.cast.iter().find(|c| c.id == id)
    }

    pub fn character_mut(&mut self, id: &str) -> Option<&mut Character> {
        self.cast.iter_mut().find(|c| c.id == id)
    }

    pub fn scene(&self, id: &str) -> Option<&Scene> {
        self.scenes.iter().find(|s| s.id == id)
    }

    pub fn scene_mut(&mut self, id: &str) -> Option<&mut Scene> {
        self.scenes.iter_mut().find(|s| s.id == id)
    }

    pub fn ensure_cast(&mut self, character: Character) {
        if let Some(existing) = self.cast.iter_mut().find(|c| c.id == character.id) {
            *existing = character;
        } else {
            self.cast.push(character);
        }
    }
}

/// The stage's place on the original studio's canvas. Coordinates in theme
/// and movie files count from the canvas's corner, not the stage's.
pub fn studio_offset(stage_height: u32) -> (f32, f32) {
    // Wide movies are 310 high and show the middle of the 354 high stage.
    let cut = (354.0 - stage_height as f32).max(0.0) * 0.5;
    (47.0, 24.0 + cut)
}

/// `common.bar_stool.swf` to `bar stool`.
fn piece_name(file: &str) -> String {
    let stem = file.strip_suffix(".swf").unwrap_or(file);
    let name = stem.split_once('.').map_or(stem, |(_, name)| name);
    let words = name.rsplit('.').next().unwrap_or(name).replace('_', " ");
    let mut letters = words.trim().chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Piece".into(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub duration: f32,
    #[serde(default)]
    pub background: Option<SceneBackground>,
    #[serde(default)]
    pub camera: Camera,
    pub actors: Vec<Actor>,
    pub props: Vec<PropObject>,
    pub sounds: Vec<SoundClip>,
    pub bubbles: Vec<Bubble>,
    pub effects: Vec<EffectObject>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            id: new_id("scene"),
            name: "Scene 1".into(),
            duration: 8.0,
            background: None,
            camera: Camera::default(),
            actors: Vec::new(),
            props: Vec::new(),
            sounds: Vec::new(),
            bubbles: Vec::new(),
            effects: Vec::new(),
        }
    }
}

impl Scene {
    pub fn actor(&self, id: &str) -> Option<&Actor> {
        self.actors.iter().find(|a| a.id == id)
    }

    pub fn actor_mut(&mut self, id: &str) -> Option<&mut Actor> {
        self.actors.iter_mut().find(|a| a.id == id)
    }

    /// Change the background. Like the original, furnished backgrounds are
    /// taken apart: each piece of furniture becomes a prop of its own, behind
    /// everything already in the scene, and leaves with the background.
    pub fn set_background(&mut self, background: Option<SceneBackground>, stage_height: u32) {
        self.props.retain(|p| !p.attached);
        self.background = background;
        self.furnish(stage_height);
    }

    /// Take a furnished background apart. Does nothing for other backgrounds.
    pub fn furnish(&mut self, stage_height: u32) {
        let Some(bg) = self.background.as_mut() else {
            return;
        };
        let Some(composite) = bg.composite.take() else {
            return;
        };
        if !composite.background.is_empty() {
            bg.file = Some(composite.background.clone());
        }
        for (role, hex) in &composite.colors {
            bg.colors.entry(role.clone()).or_insert_with(|| hex.clone());
        }
        let (ox, oy) = studio_offset(stage_height);
        let mut pieces: Vec<PropObject> = composite
            .layers
            .iter()
            .map(|layer| {
                let mut p = PropObject::new(layer.file.clone(), piece_name(&layer.file), layer.index);
                (p.x, p.y) = (layer.x - ox, layer.y - oy);
                (p.scale_x, p.scale_y) = (layer.scale_x, layer.scale_y);
                p.rotation = layer.rotation;
                p.flip = layer.face < 0;
                p.colors = layer.colors.clone();
                p.attached = true;
                p
            })
            .collect();
        pieces.sort_by_key(|p| p.layer);
        let layers = || {
            let props = self.props.iter().map(|p| p.layer);
            let actors = self.actors.iter().map(|a| a.layer);
            let bubbles = self.bubbles.iter().map(|b| b.layer);
            props.chain(actors).chain(bubbles).chain(self.effects.iter().map(|e| e.layer))
        };
        let lowest = layers().min().unwrap_or(1);
        // Make room below everything else.
        let shift = (pieces.len() as i32 + 1 - lowest).max(0);
        for p in &mut self.props {
            p.layer += shift;
        }
        for a in &mut self.actors {
            a.layer += shift;
        }
        for b in &mut self.bubbles {
            b.layer += shift;
        }
        for e in &mut self.effects {
            e.layer += shift;
        }
        for (i, p) in pieces.iter_mut().enumerate() {
            p.layer = i as i32 + 1;
        }
        self.props.splice(0..0, pieces);
    }

    pub fn next_layer(&self) -> i32 {
        self.actors
            .iter()
            .map(|a| a.layer)
            .chain(self.props.iter().map(|p| p.layer))
            .max()
            .unwrap_or(0)
            + 1
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneBackground {
    pub asset_id: String,
    pub name: String,
    pub file: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub composite: Option<CompositeBackground>,
    /// Legacy semantic recoloring of the background art (`ccColorA`, ...).
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    /// How far the backdrop was dragged from its usual place.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub x: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub y: f32,
    /// Size of the backdrop around the middle of the stage.
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default)]
    pub flip: bool,
    /// Drawings inside the backdrop that were rearranged, by their depth in it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<u16, BackdropPart>,
}

/// What was done to one drawing inside a backdrop: a chair, a cloud, a lamp.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BackdropPart {
    /// How far it was moved, in units of the backdrop.
    pub x: f32,
    pub y: f32,
    /// Size and angle around its own middle.
    pub scale: f32,
    pub rotation: f32,
    pub flip: bool,
    /// Taken out of the picture.
    pub removed: bool,
}

impl Default for BackdropPart {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0, flip: false, removed: false }
    }
}

impl Default for SceneBackground {
    fn default() -> Self {
        Self {
            asset_id: String::new(),
            name: String::new(),
            file: None,
            color: None,
            composite: None,
            colors: BTreeMap::new(),
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            flip: false,
            parts: BTreeMap::new(),
        }
    }
}

impl SceneBackground {
    pub fn from_entry(entry: &AssetEntry) -> Self {
        Self {
            asset_id: entry.id.clone(),
            name: entry.name.clone(),
            file: Some(entry.file.clone()).filter(|f| !f.is_empty()),
            composite: entry.composite.clone(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Camera {
    /// Screen-space pan offset (classic editor semantics).
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
    pub rotation: f32,
    /// Optional animated camera keys (legacy `effectAsset` shots). When empty
    /// the base fields above are used.
    #[serde(default)]
    pub keys: Vec<CameraKey>,
}

/// One camera shot key. `x`/`y` use the same screen-space pan convention as
/// [`Camera`], `time` is scene-local seconds.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct CameraKey {
    pub time: f32,
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
    pub rotation: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            rotation: 0.0,
            keys: Vec::new(),
        }
    }
}

impl Default for CameraKey {
    fn default() -> Self {
        Self {
            time: 0.0,
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            rotation: 0.0,
        }
    }
}

impl Camera {
    pub fn sanitized(&self) -> Camera {
        Camera {
            x: self.x,
            y: self.y,
            zoom: if self.zoom <= 0.0 { 1.0 } else { self.zoom },
            rotation: self.rotation,
            keys: Vec::new(),
        }
    }

    /// Interpolate animated keys at scene-local time `t`.
    pub fn sampled(&self, t: f32) -> Camera {
        if self.keys.is_empty() {
            return self.sanitized();
        }
        let mut keys = self.keys.clone();
        keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        let at = |k: &CameraKey| Camera {
            x: k.x,
            y: k.y,
            zoom: if k.zoom <= 0.0 { 1.0 } else { k.zoom },
            rotation: k.rotation,
            keys: Vec::new(),
        };
        if t <= keys[0].time {
            return at(&keys[0]);
        }
        let last = keys[keys.len() - 1];
        if t >= last.time {
            return at(&last);
        }
        for pair in keys.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if t >= a.time && t <= b.time {
                let span = (b.time - a.time).max(0.0001);
                let u = ((t - a.time) / span).clamp(0.0, 1.0);
                return Camera {
                    x: a.x + (b.x - a.x) * u,
                    y: a.y + (b.y - a.y) * u,
                    zoom: (a.zoom + (b.zoom - a.zoom) * u).max(0.05),
                    rotation: a.rotation + (b.rotation - a.rotation) * u,
                    keys: Vec::new(),
                };
            }
        }
        at(&last)
    }
}

/// What `Actor::y` refers to vertically.
///
/// Zapper's editor places characters by their feet, which keeps them planted
/// on a ground line. Classic GoAnimate movies instead store the position of
/// the character clip's registration point (the skeleton root at the hips),
/// so imported actors keep that convention to preserve authored motion.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActorAnchor {
    #[default]
    Feet,
    Origin,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Actor {
    pub id: String,
    pub character_id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// Height relative to width. 1 keeps the character's own proportions.
    #[serde(default = "default_one")]
    pub stretch: f32,
    pub rotation: f32,
    pub flip: bool,
    pub opacity: f32,
    pub layer: i32,
    pub start: f32,
    pub duration: f32,
    pub cues: Vec<ActionCue>,
    #[serde(default)]
    pub speech: Vec<SpeechCue>,
    #[serde(default)]
    pub hidden: bool,
    /// Cannot be picked or dragged on the stage.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Whether `y` is the feet line or the clip origin. Legacy imports use
    /// [`ActorAnchor::Origin`]; new actors use the feet.
    #[serde(default)]
    pub anchor: ActorAnchor,
    /// Optional legacy motion path (start/end positions authored as comma
    /// separated `x`/`y` values in the movie XML).
    #[serde(default)]
    pub motion: Option<MotionPath>,
    /// Look straight into the camera, as if talking to the viewer.
    #[serde(default, skip_serializing_if = "is_false")]
    pub look_at_camera: bool,
    /// Id of a prop they have in their hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    /// Id of a prop they wear on the head: a hat, glasses, a mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worn: Option<String>,
    /// How it appears, and how it goes away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<Transition>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl Actor {
    pub fn new(character: &Character, layer: i32) -> Self {
        Self {
            id: new_id("actor"),
            character_id: character.id.clone(),
            name: character.name.clone(),
            x: 120.0,
            y: 300.0,
            scale: 1.0,
            stretch: 1.0,
            rotation: 0.0,
            flip: false,
            opacity: 1.0,
            layer,
            start: 0.0,
            duration: 0.0,
            cues: vec![ActionCue {
                time: 0.0,
                action_id: "stand".into(),
                facial_id: None,
                looped: true,
                phase: 0.0,
                speed: 1.0,
            }],
            speech: Vec::new(),
            hidden: false,
            locked: false,
            anchor: ActorAnchor::Feet,
            motion: None,
            look_at_camera: false,
            held: None,
            worn: None,
            enter: None,
            exit: None,
        }
    }

    /// Position, width and height scale, rotation and flip at `local_t`
    /// seconds, applying an optional motion path over the scene.
    pub fn transform_at(
        &self,
        local_t: f32,
        scene_duration: f32,
    ) -> (f32, f32, f32, f32, f32, bool) {
        let end = if self.duration > 0.0 {
            self.duration
        } else {
            scene_duration.max(0.0001)
        };
        if let Some(motion) = &self.motion {
            if let Some(p) = motion.sample(local_t.clamp(0.0, end)) {
                return (
                    p.x,
                    p.y,
                    p.scale_x.max(0.01),
                    p.scale_y.max(0.01),
                    p.rotation,
                    p.flip,
                );
            }
        }
        (
            self.x,
            self.y,
            self.scale.max(0.01),
            (self.scale * self.stretch).max(0.01),
            self.rotation,
            self.flip,
        )
    }

    /// How visible the character is at `local_t`: its own opacity, faded by
    /// its keyframes. Sampled over the same span as [`Self::transform_at`].
    pub fn opacity_at(&self, local_t: f32, scene_duration: f32) -> f32 {
        let end = if self.duration > 0.0 { self.duration } else { scene_duration.max(0.0001) };
        let keyed = self.motion.as_ref().and_then(|m| m.sample(local_t.clamp(0.0, end)));
        self.opacity * keyed.map_or(1.0, |p| p.opacity.clamp(0.0, 1.0))
    }

    pub fn end(&self, scene_duration: f32) -> f32 {
        if self.duration <= 0.0 {
            scene_duration
        } else {
            self.start + self.duration
        }
    }

    pub fn visible_at(&self, t: f32, scene_duration: f32) -> bool {
        !self.hidden && t >= self.start - 0.0001 && t <= self.end(scene_duration) + 0.0001
    }

    pub fn cue_at(&self, local_t: f32) -> Option<&ActionCue> {
        self.cues
            .iter()
            .filter(|c| c.time <= local_t + 0.0001)
            .max_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal))
    }

    pub fn speech_at(&self, local_t: f32) -> Option<&SpeechCue> {
        self.speech.iter().find(|s| {
            local_t >= s.time - 0.0001 && local_t <= s.time + s.duration + 0.0001
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionCue {
    pub time: f32,
    pub action_id: String,
    pub facial_id: Option<String>,
    pub looped: bool,
    /// Seconds of this action already played before the cue starts.
    ///
    /// Classic movies keep an action running across scene cuts when the same
    /// character continues the same pose, so a held "sad" slump or a dance
    /// loop does not restart at every scene.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub phase: f32,
    /// How fast the action plays; 1 is as drawn.
    #[serde(default = "default_one", skip_serializing_if = "is_one")]
    pub speed: f32,
}

impl ActionCue {
    /// Seconds of the action that have played at a moment of the actor's time.
    pub fn played(&self, local_t: f32) -> f32 {
        self.phase.max(0.0) + (local_t - self.time).max(0.0) * playing_speed(self.speed)
    }
}

/// Slower or faster than this looks like a fault, not like an animation.
pub const SPEEDS: std::ops::RangeInclusive<f32> = 0.25..=4.0;

/// The speed an animation is shown at. The stored one may be outside the
/// limits, so making a scene longer and shorter again gives back the old speed.
pub fn playing_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(*SPEEDS.start(), *SPEEDS.end())
    } else {
        1.0
    }
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpeechCue {
    pub time: f32,
    pub duration: f32,
    pub text: String,
    pub voice: String,
    pub pitch: i32,
    pub speed: i32,
    #[serde(default)]
    pub audio_file: Option<String>,
    #[serde(default)]
    pub estimate: bool,
    /// Whether the renderer should draw Zapper's automatic speech bubble for
    /// this cue. Imported legacy movies already have hand-placed bubbles and
    /// set this to `false`.
    #[serde(default = "default_true")]
    pub show_bubble: bool,
    /// Loudness; 1 is as recorded.
    #[serde(default = "default_one")]
    pub volume: f32,
    /// Seconds cut off the beginning.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trim: f32,
    /// Set once a line is cropped: the length it was spoken to fit before
    /// that, or 0 for its natural length. Cropping never changes the pace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<f32>,
}

/// How far mouths open for each voice, by [`SpeechCue::voice_key`]: a value
/// from 0 (closed) to 99 for every 1/[`VOICE_RATE`] s.
pub type VoiceLevels = std::collections::HashMap<String, Vec<f32>>;

pub const VOICE_RATE: f32 = 24.0;

impl SpeechCue {
    /// The length the whole line is spoken to fit; 0 if it takes its time.
    pub fn fitted(&self) -> f32 {
        self.whole.unwrap_or(self.duration)
    }

    /// Cut `front` seconds off the beginning and keep `length` seconds.
    pub fn crop(&mut self, front: f32, length: f32) {
        self.whole = Some(self.whole.unwrap_or(if self.estimate { 0.0 } else { self.duration }));
        self.estimate = false;
        self.trim = (self.trim + front).max(0.0);
        self.duration = length;
    }

    /// The same for every line that sounds the same.
    pub fn voice_key(&self) -> String {
        match &self.audio_file {
            Some(file) => format!("file:{file}"),
            None => format!(
                "say:{}:{}:{}:{}:{}",
                self.voice,
                self.pitch,
                self.speed,
                self.fitted(),
                self.text
            ),
        }
    }
}

impl Default for SpeechCue {
    fn default() -> Self {
        Self {
            time: 0.0,
            duration: 2.0,
            text: String::new(),
            voice: "en-us".into(),
            pitch: 0,
            speed: 0,
            audio_file: None,
            estimate: true,
            show_bubble: true,
            volume: 1.0,
            trim: 0.0,
            whole: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PropObject {
    pub id: String,
    pub asset_id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    pub flip: bool,
    pub opacity: f32,
    pub layer: i32,
    pub start: f32,
    pub duration: f32,
    #[serde(default)]
    pub hidden: bool,
    /// Cannot be picked or dragged on the stage.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Legacy semantic prop colors (`ccColorA`, `ccColorB`, ...).
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub motion: Option<MotionPath>,
    /// Came with the scene's background, and leaves with it.
    #[serde(default)]
    pub attached: bool,
    /// How fast its animation plays; 1 is as drawn.
    #[serde(default = "default_one", skip_serializing_if = "is_one")]
    pub speed: f32,
    /// How it appears, and how it goes away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<Transition>,
}

impl PropObject {
    pub fn new(asset_id: impl Into<String>, name: impl Into<String>, layer: i32) -> Self {
        Self {
            id: new_id("prop"),
            asset_id: asset_id.into(),
            name: name.into(),
            x: 275.0,
            y: 300.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            flip: false,
            opacity: 1.0,
            layer,
            start: 0.0,
            duration: 0.0,
            hidden: false,
            locked: false,
            colors: BTreeMap::new(),
            motion: None,
            attached: false,
            speed: 1.0,
            enter: None,
            exit: None,
        }
    }

    /// Position/scale/rotation/flip at `local_t` seconds.
    pub fn transform_at(
        &self,
        local_t: f32,
        scene_duration: f32,
    ) -> (f32, f32, f32, f32, f32, bool) {
        let end = if self.duration > 0.0 {
            // Unlike a character's, the movement counts from the scene's start.
            self.start + self.duration
        } else {
            scene_duration.max(0.0001)
        };
        if let Some(motion) = &self.motion {
            if let Some(p) = motion.sample(local_t.clamp(0.0, end)) {
                return (
                    p.x,
                    p.y,
                    p.scale_x.max(0.01),
                    p.scale_y.max(0.01),
                    p.rotation,
                    p.flip,
                );
            }
        }
        (
            self.x,
            self.y,
            self.scale_x,
            self.scale_y,
            self.rotation,
            self.flip,
        )
    }

    /// How visible the prop is at `local_t`: its own opacity, faded by its
    /// keyframes. Sampled over the same span as [`Self::transform_at`].
    pub fn opacity_at(&self, local_t: f32, scene_duration: f32) -> f32 {
        let end = if self.duration > 0.0 { self.start + self.duration } else { scene_duration.max(0.0001) };
        let keyed = self.motion.as_ref().and_then(|m| m.sample(local_t.clamp(0.0, end)));
        self.opacity * keyed.map_or(1.0, |p| p.opacity.clamp(0.0, 1.0))
    }

    pub fn visible_at(&self, t: f32, scene_duration: f32) -> bool {
        if self.hidden {
            return false;
        }
        let end = if self.duration <= 0.0 {
            scene_duration
        } else {
            self.start + self.duration
        };
        t >= self.start - 0.0001 && t <= end + 0.0001
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoundClip {
    pub id: String,
    pub asset_id: String,
    pub name: String,
    pub start: f32,
    pub duration: f32,
    pub volume: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub looped: bool,
    /// Seconds cut off the beginning.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trim: f32,
}

impl SoundClip {
    pub fn new(asset_id: impl Into<String>, name: impl Into<String>, duration: f32) -> Self {
        Self {
            id: new_id("sound"),
            asset_id: asset_id.into(),
            name: name.into(),
            start: 0.0,
            duration,
            volume: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            file: None,
            looped: false,
            trim: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum BubbleKind {
    #[default]
    Speech,
    Thought,
    Shout,
    Caption,
    Sign,
    Blank,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bubble {
    pub id: String,
    pub kind: BubbleKind,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: String,
    pub text_color: String,
    pub outline: String,
    pub font_size: f32,
    /// Where the font is from and its name. Empty for the built-in one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub font: String,
    #[serde(default = "default_true")]
    pub bold: bool,
    pub start: f32,
    pub duration: f32,
    #[serde(default)]
    pub tail_x: f32,
    #[serde(default)]
    pub tail_y: f32,
    #[serde(default)]
    pub layer: i32,
    #[serde(default)]
    pub hidden: bool,
    /// Cannot be picked or dragged on the stage.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// How it appears, and how it goes away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<Transition>,
}

impl Default for Bubble {
    fn default() -> Self {
        Self {
            id: new_id("bubble"),
            kind: BubbleKind::Speech,
            text: "Say something!".into(),
            x: 275.0,
            y: 95.0,
            w: 210.0,
            h: 92.0,
            color: "#FFFFFF".into(),
            text_color: "#20242B".into(),
            outline: "#20242B".into(),
            font_size: 18.0,
            font: String::new(),
            bold: true,
            start: 0.0,
            duration: 3.0,
            tail_x: 0.0,
            tail_y: 40.0,
            layer: 100,
            hidden: false,
            locked: false,
            enter: None,
            exit: None,
        }
    }
}

impl Bubble {
    pub fn visible_at(&self, t: f32) -> bool {
        !self.hidden && t >= self.start - 0.0001 && t <= self.start + self.duration + 0.0001
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EffectObject {
    pub id: String,
    pub asset_id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub rotation: f32,
    pub opacity: f32,
    pub layer: i32,
    pub start: f32,
    /// Seconds on screen. Zero lasts until the end of the scene.
    pub duration: f32,
    #[serde(default)]
    pub hidden: bool,
    /// Cannot be picked or dragged on the stage.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Whether a shake or flip moves the scene before the camera films it,
    /// instead of moving the finished picture.
    #[serde(default)]
    pub inside_camera: bool,
}

impl EffectObject {
    pub fn end(&self, scene_duration: f32) -> f32 {
        if self.duration <= 0.0 {
            scene_duration
        } else {
            self.start + self.duration
        }
    }

    pub fn visible_at(&self, t: f32, scene_duration: f32) -> bool {
        !self.hidden && t >= self.start - 0.0001 && t <= self.end(scene_duration) + 0.0001
    }

    /// The built-in effect this is, if it has no artwork of its own.
    pub fn scripted(&self) -> Option<ScriptedEffect> {
        ScriptedEffect::from_id(&self.asset_id)
    }
}

/// Classic effects that are rules instead of artwork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptedEffect {
    Earthquake,
    Hovering,
    BumpyRide,
    UpsideDown,
    Grayscale,
    Sepia,
    DoubleRedAlert,
    FadeIn,
    FadeOut,
    Firework,
    FireSpring,
}

impl ScriptedEffect {
    pub const ALL: [ScriptedEffect; 11] = [
        Self::Earthquake,
        Self::Hovering,
        Self::BumpyRide,
        Self::UpsideDown,
        Self::Grayscale,
        Self::Sepia,
        Self::DoubleRedAlert,
        Self::FadeIn,
        Self::FadeOut,
        Self::Firework,
        Self::FireSpring,
    ];

    /// Catalog id, spelled the way the classic themes spell it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Earthquake => "earthquake",
            Self::Hovering => "hovering",
            Self::BumpyRide => "bumpyride",
            Self::UpsideDown => "upsideDown",
            Self::Grayscale => "effect_grayscale",
            Self::Sepia => "effect_spedia",
            Self::DoubleRedAlert => "dra",
            Self::FadeIn => "fadeInEx",
            Self::FadeOut => "fadeOutEx",
            Self::Firework => "firework",
            Self::FireSpring => "firespring",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Earthquake => "Earthquake",
            Self::Hovering => "Hovering",
            Self::BumpyRide => "Bumpy ride",
            Self::UpsideDown => "Upside Down",
            Self::Grayscale => "Grayscale",
            Self::Sepia => "Sepia",
            Self::DoubleRedAlert => "Double Red Alert",
            Self::FadeIn => "Fade In",
            Self::FadeOut => "Fade Out",
            Self::Firework => "Firework",
            Self::FireSpring => "Fire Spring",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }
}

// ---------------------------------------------------------------------------
// Timeline evaluation
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ActorPose {
    pub action_id: String,
    pub facial_id: Option<String>,
    pub action_time: f32,
    pub action_frame: u32,
    pub action_frames: u32,
    /// Whether the action repeats. The renderer wraps or holds using the
    /// clip's real length, because catalog frame counts are often wrong.
    pub looped: bool,
    pub speaking: bool,
}

pub fn evaluate_actor(actor: &Actor, catalog: &ThemeCatalog, character: &Character, local_t: f32) -> ActorPose {
    let cue = actor.cue_at(local_t).cloned().unwrap_or(ActionCue {
        time: 0.0,
        action_id: "stand".into(),
        facial_id: None,
        looped: true,
        phase: 0.0,
        speed: 1.0,
    });
    let action_time = cue.played(local_t);
    let def = catalog.action_for(
        if character.kind == CharacterKind::Modular {
            Some(character.bodyshape.as_str())
        } else {
            None
        },
        &cue.action_id,
    );
    let action_frames = def.map(|a| a.total_frames.max(1)).unwrap_or(24);
    let fps = 24.0;
    let mut frame = (action_time * fps).floor() as u32;
    let looped = cue.looped && def.map(|a| a.looped).unwrap_or(true);
    if looped {
        frame %= action_frames;
    } else {
        frame = frame.min(action_frames.saturating_sub(1));
    }
    let speech = actor.speech_at(local_t);
    let mut facial = cue.facial_id.clone().or_else(|| def.and_then(|a| a.facial.clone()));
    if let Some(s) = speech {
        // Ready-made characters have whole talking heads. Others keep their
        // expression and only move the mouth, as do imported movies, which
        // choose a head for every scene.
        if character.kind == CharacterKind::Prebuilt && cue.facial_id.is_none() && s.time <= local_t && local_t <= s.time + s.duration {
            facial = Some(if s.text.ends_with('?') {
                "head_talk_a".into()
            } else {
                "head_talk_b".into()
            });
        }
    }
    ActorPose {
        action_id: cue.action_id,
        facial_id: facial,
        action_time,
        action_frame: frame,
        action_frames,
        looped,
        speaking: speech.is_some(),
    }
}

// ---------------------------------------------------------------------------
// Small utilities
// ---------------------------------------------------------------------------

pub fn new_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    format!("{prefix}_{:x}{:04x}", t, n as u16)
}

pub fn now_string() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

pub fn format_time(t: f32) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor() as u32;
    let s = t - m as f32 * 60.0;
    format!("{m}:{s:05.2}")
}

/// An enter or exit effect, like the original video maker's: the classic
/// Flash transitions (`fl.transitions`) the player used for them.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    /// Seconds. The original's default was 24 frames.
    #[serde(default = "default_one")]
    pub duration: f32,
    /// Where a wipe starts.
    #[serde(default)]
    pub from: Edge,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    Fade,
    Wipe,
    /// A square opening from the middle.
    Iris,
    IrisCircle,
    Blinds,
    PixelDissolve,
    Blur,
    /// A flash of light, like a photograph.
    Photo,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 8] = [
        TransitionKind::Fade,
        TransitionKind::Wipe,
        TransitionKind::Iris,
        TransitionKind::IrisCircle,
        TransitionKind::Blinds,
        TransitionKind::PixelDissolve,
        TransitionKind::Blur,
        TransitionKind::Photo,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TransitionKind::Fade => "Fade",
            TransitionKind::Wipe => "Wipe",
            TransitionKind::Iris => "Iris",
            TransitionKind::IrisCircle => "Iris circle",
            TransitionKind::Blinds => "Blinds",
            TransitionKind::PixelDissolve => "Pixel dissolve",
            TransitionKind::Blur => "Blur",
            TransitionKind::Photo => "Photo",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// The original's default.
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];

    pub fn name(self) -> &'static str {
        match self {
            Edge::Top => "From the top",
            Edge::Bottom => "From the bottom",
            Edge::Left => "From the left",
            Edge::Right => "From the right",
        }
    }
}

impl Transition {
    pub fn new(kind: TransitionKind) -> Self {
        Self { kind, duration: 1.0, from: Edge::default() }
    }

    /// The effect running at `t` for something seen from `start` to `end`,
    /// and how much of it is seen, from 0 to 1. While entering and leaving
    /// at once, the less seen counts.
    pub fn progress(ends: (Option<&Transition>, Option<&Transition>), start: f32, end: f32, t: f32) -> Option<(Transition, f32)> {
        if t < start || t > end {
            return None;
        }
        let part = |tr: &Transition, gone: f32| {
            let length = tr.duration.max(0.0);
            (gone < length).then(|| (*tr, (gone / length).clamp(0.0, 1.0)))
        };
        let entering = ends.0.and_then(|tr| part(tr, t - start));
        let leaving = ends.1.and_then(|tr| part(tr, end - t));
        match (entering, leaving) {
            (Some(a), Some(b)) => Some(if b.1 < a.1 { b } else { a }),
            (a, b) => a.or(b),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_camera_shows_the_scene_at_normal_size() {
        assert_eq!(Scene::default().camera.zoom, 1.0);
        assert_eq!(CameraKey::default().zoom, 1.0);
    }

    #[test]
    fn projects_saved_before_stretching_still_open() {
        let character = Character::default();
        let mut json = serde_json::to_value(Actor::new(&character, 1)).unwrap();
        json.as_object_mut().unwrap().remove("stretch");
        let mut actor: Actor = serde_json::from_value(json).unwrap();
        actor.scale = 2.0;
        let (_, _, w, h, _, _) = actor.transform_at(0.0, 1.0);
        assert_eq!((w, h), (2.0, 2.0));
        actor.stretch = 0.5;
        assert_eq!(actor.transform_at(0.0, 1.0).3, 1.0);
    }

    #[test]
    fn an_effect_without_a_length_lasts_the_whole_scene() {
        let effect = EffectObject {
            id: "fx".into(),
            asset_id: "earthquake".into(),
            name: String::new(),
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotation: 0.0,
            opacity: 1.0,
            layer: 0,
            start: 0.0,
            duration: 0.0,
            hidden: false,
            locked: false,
            inside_camera: false,
        };
        assert!(effect.visible_at(9.9, 10.0) && !effect.visible_at(10.1, 10.0));
        assert_eq!(effect.scripted(), Some(ScriptedEffect::Earthquake));
    }

    #[test]
    fn shading_preserves_outlines() {
        let ink = [0, 0, 0, 255];
        assert_eq!(shade_to_role(ink, [255, 0, 0, 255]), ink);
        let c = shade_to_role([0xC2, 0xC2, 0xC2, 255], [0x99, 0x33, 0x33, 255]);
        assert!(c[0] > c[1]);
    }

    #[test]
    fn project_duration_adds_scenes() {
        let mut p = Project::default();
        p.scenes[0].duration = 4.0;
        let mut s = Scene::default();
        s.duration = 6.0;
        p.scenes.push(s);
        assert!((p.duration() - 10.0).abs() < 1e-6);
    }

    fn two_keys(ease: Ease) -> MotionPath {
        let a = MotionPoint { t: 0.0, x: 0.0, ease, ..MotionPoint::default() };
        let b = MotionPoint { t: 1.0, x: 100.0, ..MotionPoint::default() };
        MotionPath::new(vec![a, b])
    }

    #[test]
    fn ease_shapes() {
        assert_eq!(Ease::Steady.shape(0.25), 0.25);
        assert!((Ease::Smooth.shape(0.5) - 0.5).abs() < 1e-6);
        assert!(Ease::Smooth.shape(0.25) < 0.25);
        assert!((Ease::SpeedUp.shape(0.5) - 0.25).abs() < 1e-6);
        assert!((Ease::SlowDown.shape(0.5) - 0.75).abs() < 1e-6);
        assert_eq!(Ease::Jump.shape(0.99), 0.0);
        for ease in Ease::ALL {
            assert_eq!(ease.shape(0.0), 0.0, "{ease:?}");
            assert!((ease.shape(1.0) - 1.0).abs() < 1e-6, "{ease:?}");
        }
    }

    #[test]
    fn sample_uses_the_ease_of_the_key_it_leaves() {
        assert!((two_keys(Ease::Steady).sample(0.25).unwrap().x - 25.0).abs() < 1e-4);
        assert!(two_keys(Ease::Smooth).sample(0.25).unwrap().x < 25.0);
        let jump = two_keys(Ease::Jump);
        assert_eq!(jump.sample(0.9).unwrap().x, 0.0);
        assert_eq!(jump.sample(1.0).unwrap().x, 100.0);
    }

    #[test]
    fn transparency_is_blended() {
        let a = MotionPoint { t: 0.0, opacity: 1.0, ..MotionPoint::default() };
        let b = MotionPoint { t: 1.0, opacity: 0.0, ..MotionPoint::default() };
        let path = MotionPath::new(vec![a, b]);
        assert!((path.sample(0.5).unwrap().opacity - 0.5).abs() < 1e-6);
        let mut actor = Actor::new(&Character::default(), 1);
        actor.opacity = 0.5;
        actor.motion = Some(path);
        assert!((actor.opacity_at(0.5, 4.0) - 0.25).abs() < 1e-6);
        let mut prop = PropObject::new("p", "p", 1);
        prop.opacity = 0.5;
        assert!((prop.opacity_at(0.5, 4.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn worn_headgear_is_saved_only_when_there_is_one() {
        let ch = Character::default();
        let mut a = Actor::new(&ch, 1);
        let plain = serde_json::to_string(&a).unwrap();
        assert!(!plain.contains("worn"), "{plain}");
        a.worn = Some("cc_crown.swf".into());
        let back: Actor = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back.worn.as_deref(), Some("cc_crown.swf"));
        let old: Actor = serde_json::from_str(&plain).unwrap();
        assert_eq!(old.worn, None);
    }

    #[test]
    fn old_keys_load_with_defaults() {
        let json = r#"{"t":0,"x":1,"y":2,"scale_x":1,"scale_y":1,"rotation":0,"flip":false}"#;
        let key: MotionPoint = serde_json::from_str(json).unwrap();
        assert_eq!(key.opacity, 1.0);
        assert_eq!(key.ease, Ease::Steady);
        let back = serde_json::to_string(&key).unwrap();
        assert!(!back.contains("opacity") && !back.contains("ease"), "{back}");
    }
}

#[cfg(test)]
mod transition_tests {
    use super::*;

    #[test]
    fn enter_and_exit_effects_run_over_their_length() {
        let enter = Transition::new(TransitionKind::Fade);
        assert_eq!(enter.duration, 1.0, "a second, like the original's 24 frames");
        let exit = Transition { duration: 0.5, ..Transition::new(TransitionKind::Wipe) };
        let ends = (Some(&enter), Some(&exit));
        // Seen from 2 to 6 seconds.
        assert_eq!(Transition::progress(ends, 2.0, 6.0, 1.0), None, "not there yet");
        let (t, p) = Transition::progress(ends, 2.0, 6.0, 2.25).unwrap();
        assert_eq!((t.kind, p), (TransitionKind::Fade, 0.25));
        assert_eq!(Transition::progress(ends, 2.0, 6.0, 4.0), None, "wholly seen in between");
        let (t, p) = Transition::progress(ends, 2.0, 6.0, 5.75).unwrap();
        assert_eq!((t.kind, p), (TransitionKind::Wipe, 0.5));
        // Too short to finish entering before leaving: the less seen counts.
        let (t, p) = Transition::progress(ends, 2.0, 2.4, 2.3).unwrap();
        assert_eq!(t.kind, TransitionKind::Wipe);
        assert!((p - 0.2).abs() < 1e-5, "{p}");
        assert_eq!(Transition::progress((None, None), 2.0, 6.0, 2.1), None);
    }

    #[test]
    fn effects_are_saved_only_when_there_are_some() {
        let ch = Character::default();
        let mut actor = Actor::new(&ch, 1);
        assert!(!serde_json::to_string(&actor).unwrap().contains("enter"));
        actor.enter = Some(Transition::new(TransitionKind::IrisCircle));
        let json = serde_json::to_string(&actor).unwrap();
        let back: Actor = serde_json::from_str(&json).unwrap();
        assert_eq!(back.enter, actor.enter);
        assert_eq!(back.exit, None);
    }
}
