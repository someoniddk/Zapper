//! Classic effects that were rules instead of artwork.
//!
//! The numbers come from the original player, see `docs/ANIMATION.md`. Where
//! the player rolled dice, a fixed sequence made from the effect's id is used,
//! so a frame looks the same in the editor, the preview and the exported video.

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, Paint, PathBuilder, Pixmap, Point, RadialGradient,
    SpreadMode, Stroke, Transform,
};
use zapper_assets::swf_import::Mat;
use zapper_core::{EffectObject, ScriptedEffect};

use crate::draw::to_transform;

const FPS: f32 = 24.0;
/// Most a hovering or bumpy scene may move, in stage units.
const MAX_BOB: f32 = 0.05 * 354.0 / 2.0;

#[rustfmt::skip]
const HOVERING: &[f32] = &[
    0.0, -0.2, -0.35, -0.5, -0.7, -0.85, -1.0, -1.2, -1.35, -1.5, -1.7, -1.85, -2.0, -2.2, -2.35,
    -2.5, -2.7, -2.85, -3.0, -3.2, -3.35, -3.5, -3.7, -3.85, -3.7, -3.6, -3.45, -3.3, -3.15, -3.05,
    -2.9, -2.75, -2.6, -2.5, -2.35, -2.2, -2.1, -1.95, -1.8, -1.65, -1.55, -1.4, -1.25, -1.1, -1.0,
    -0.85, -0.7, -0.6, -0.45, -0.3, -0.15, -0.05, 0.1, 0.25, 0.4, 0.5, 0.65, 0.8, 0.9, 1.05, 1.2,
    1.35, 1.45, 1.6, 1.75, 1.9, 2.0, 2.15, 2.1, 2.05, 2.0, 2.0, 1.95, 1.9, 1.85, 1.8, 1.75, 1.7,
    1.7, 1.65, 1.6, 1.55, 1.5, 1.45, 1.45, 1.4, 1.35, 1.3, 1.25, 1.2, 1.15, 1.15, 1.1, 1.05, 1.0,
    0.95, 0.9, 0.85, 0.85, 0.8, 0.75, 0.7, 0.65, 0.6, 0.6, 0.55, 0.5, 0.45, 0.4, 0.35, 0.3, 0.3,
    0.25, 0.2, 0.15, 0.15,
];

#[rustfmt::skip]
const BUMPY_RIDE: &[f32] = &[
    0.0, 2.0, 4.0, 3.0, 2.0, 1.0, 0.0, 0.75, 1.5, 2.25, 3.0, 2.0, 1.0, 0.0, -1.0, 0.15, 1.35, 2.5,
    3.65, 4.85, 6.0, -0.65, -7.35, -14.0, -4.0, 6.0, 3.7, 1.4, -0.85, -3.15, -5.45, -7.7, -10.0,
    -3.35, 3.35, 10.0, 4.5, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 1.5, -1.0, -3.5, -6.0, -4.75, -3.5,
    -2.25, -1.0, -3.85, -6.7, -9.55, -12.45, -15.3, -18.15, -21.0, -18.2, -15.4, -12.6, -9.8, -7.0,
    -8.0, -9.0, -10.0, -11.0, -12.0, -13.0, -12.0, -11.0, -10.0, -9.0, -8.0, -7.0, -8.0, -9.0,
    -10.0, -11.0, -12.0, -13.0, -10.45, -7.85, -5.3, -2.7, -0.15, 2.45, 5.0, 2.0, -1.0, -4.0, -7.0,
    -10.0, -13.0, -13.0, -13.0, -13.0, -13.0, -2.0,
];

/// A repeatable stand-in for `Math.random()`.
struct Dice(u64);

impl Dice {
    fn new(id: &str, salt: u64) -> Self {
        let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
        });
        Self(hash ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    /// The next number from 0 up to 1.
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn pick(&mut self, n: usize) -> usize {
        ((self.roll() * n as f32) as usize).min(n - 1)
    }
}

/// The moment an effect is asked to draw.
#[derive(Clone, Copy)]
pub struct Moment {
    /// Seconds into the scene.
    pub t: f32,
    pub scene_duration: f32,
    /// Stage size.
    pub size: (f32, f32),
}

impl Moment {
    /// Frames since the scene began, counted from zero.
    fn frame(self) -> i64 {
        (self.t * FPS + 0.01).floor() as i64
    }

    fn scene_frames(self) -> i64 {
        ((self.scene_duration * FPS).round() as i64).max(1)
    }

    /// First and last frame of an effect.
    fn span(self, e: &EffectObject) -> (i64, i64) {
        let first = (e.start * FPS).round() as i64;
        let last = if e.duration <= 0.0 {
            self.scene_frames() - 1
        } else {
            first + (e.duration * FPS + 0.01).floor() as i64
        };
        (first, last.max(first))
    }
}

/// How a shaking, floating or flipped scene is moved, in stage units.
pub fn scene_motion(effect: &EffectObject, now: Moment) -> Option<Mat> {
    let kind = effect.scripted()?;
    if !effect.visible_at(now.t, now.scene_duration) {
        return None;
    }
    let bob = |steps: &[f32]| {
        let y = steps[now.frame().rem_euclid(steps.len() as i64) as usize];
        Mat {
            ty: y.clamp(-MAX_BOB, MAX_BOB),
            ..Mat::IDENTITY
        }
    };
    match kind {
        ScriptedEffect::Earthquake => {
            // The player put the scene back in place on its last frame.
            if now.frame() >= now.scene_frames() - 1 {
                return None;
            }
            const GROW: f32 = 1.05;
            let mut dice = Dice::new(&effect.id, now.frame() as u64);
            let mut jolt = || -10.0 + (dice.roll() * 20.0 - 10.0).round();
            // It grew from the corner of the studio canvas, not of the screen.
            let (left, top) = (47.0, if now.size.1 <= 310.5 { 46.0 } else { 24.0 });
            Some(Mat {
                a: GROW,
                d: GROW,
                tx: left * (GROW - 1.0) + jolt(),
                ty: top * (GROW - 1.0) + jolt(),
                ..Mat::IDENTITY
            })
        }
        ScriptedEffect::Hovering => Some(bob(HOVERING)),
        ScriptedEffect::BumpyRide => Some(bob(BUMPY_RIDE)),
        ScriptedEffect::UpsideDown => Some(Mat {
            d: -1.0,
            ty: now.size.1,
            ..Mat::IDENTITY
        }),
        _ => None,
    }
}

/// Draw a fade or a particle effect. `world` maps stage units to pixels.
pub fn draw(canvas: &mut Pixmap, effect: &EffectObject, now: Moment, world: Mat) {
    match effect.scripted() {
        Some(ScriptedEffect::FadeIn) => cover(canvas, 1.0 - fade_progress(effect, now)),
        Some(ScriptedEffect::FadeOut) => cover(canvas, fade_progress(effect, now)),
        Some(ScriptedEffect::Firework) => fireworks(canvas, effect, now, world),
        Some(ScriptedEffect::FireSpring) => fire_springs(canvas, effect, now, world),
        _ => {}
    }
}

fn fade_progress(effect: &EffectObject, now: Moment) -> f32 {
    let (first, last) = now.span(effect);
    let whole = first == 0 && last == now.scene_frames() - 1;
    // The player counted frames from one here.
    let k = now.frame() + 1;
    let done = if whole {
        (k + 1) as f32 / (now.scene_frames() - 1).max(1) as f32
    } else {
        (k - first) as f32 / (last - first).max(1) as f32
    };
    (done.clamp(0.0, 1.0) * 100.0).round() / 100.0
}

fn cover(canvas: &mut Pixmap, alpha: f32) {
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba(0.0, 0.0, 0.0, alpha.clamp(0.0, 1.0)).expect("in range"));
    let (w, h) = (canvas.width() as f32, canvas.height() as f32);
    let all = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h).expect("not empty");
    canvas.fill_rect(all, &paint, Transform::identity(), None);
}

/// Where a firework's beam is after `tick` frames: start, length, thickness
/// and strength, as drawn in the original artwork.
fn beam(tick: usize) -> (f32, f32, f32, f32) {
    const STREAK: [(f32, f32); 10] = [
        (4.0, 31.0), (19.0, 31.0), (34.0, 28.0), (48.0, 26.0), (61.0, 24.0),
        (73.0, 22.0), (83.0, 21.0), (93.0, 18.0), (101.0, 18.0), (109.0, 17.0),
    ];
    match tick {
        // A spark in the middle, then a streak, then a dying ember.
        0..=3 => (4.0 + tick as f32 * 2.0, 3.0, 8.0, 1.0),
        4..=13 => {
            let (at, len) = STREAK[tick - 4];
            (at, len, 3.0, 0.92 - (tick - 4) as f32 * 0.022)
        }
        _ => {
            let k = (tick - 14) as f32 / 26.0;
            let at = 123.0 + 59.0 * (1.0 - (1.0 - k) * (1.0 - k));
            (at, 1.0, 4.0, 0.85 * (1.0 - k).powf(1.4))
        }
    }
}

fn fireworks(canvas: &mut Pixmap, effect: &EffectObject, now: Moment, world: Mat) {
    const TICKS: i64 = 40;
    const EVERY: i64 = 6;
    const COLORS: [[u8; 3]; 6] = [
        [255, 0, 255], [255, 255, 0], [0, 255, 0], [0, 255, 255], [255, 0, 0], [153, 0, 255],
    ];
    let (first, _) = now.span(effect);
    let frame = now.frame() - first;
    // Rockets launched long enough ago have burnt out.
    let oldest = (frame - 2 * TICKS - 8).max(0) / EVERY;
    for n in oldest..=frame / EVERY {
        let mut dice = Dice::new(&effect.id, n as u64);
        let delay = ((100.0 + dice.roll() * 200.0) / 1000.0 * FPS).round() as i64;
        let repeats = 1 + dice.pick(2) as i64;
        for again in 0..repeats {
            let (x, y) = (dice.roll() * now.size.0, dice.roll() * now.size.1);
            let size = 0.5 + dice.roll() * 1.2;
            let [r, g, b] = COLORS[dice.pick(COLORS.len())];
            let angles: Vec<f32> = (0..15 + dice.pick(10)).map(|_| dice.roll() * 360.0).collect();
            let tick = frame - n * EVERY - delay - again * TICKS;
            if !(0..TICKS).contains(&tick) {
                continue;
            }
            let (at, len, thick, strength) = beam(tick as usize);
            let mut flicker = Dice::new(&effect.id, (n * 1000 + tick) as u64 ^ 0xF1C4);
            for angle in angles {
                let glow = if tick < 15 { 1.0 } else { 0.5 + flicker.roll() * 0.5 };
                let (sin, cos) = angle.to_radians().sin_cos();
                let mut path = PathBuilder::new();
                path.move_to(x + cos * at * size, y + sin * at * size);
                path.line_to(x + cos * (at + len) * size, y + sin * (at + len) * size);
                let Some(path) = path.finish() else { continue };
                let mut paint = Paint::default();
                paint.anti_alias = true;
                let alpha = (strength * glow * effect.opacity).clamp(0.0, 1.0);
                paint.set_color_rgba8(r, g, b, (alpha * 255.0) as u8);
                let stroke = Stroke {
                    width: thick * size,
                    line_cap: LineCap::Round,
                    ..Default::default()
                };
                canvas.stroke_path(&path, &paint, &stroke, to_transform(world), None);
            }
        }
    }
}

fn fire_springs(canvas: &mut Pixmap, effect: &EffectObject, now: Moment, world: Mat) {
    const STEP_MS: f32 = 25.0;
    let (first, _) = now.span(effect);
    let ms = (now.frame() - first) as f32 * 1000.0 / FPS;
    let mut dice = Dice::new(&effect.id, 0);
    let fountains = 4 + dice.pick(2);
    for f in 0..fountains {
        let x0 = (f + 1) as f32 * now.size.0 / (fountains + 1) as f32;
        let springs = 5 + dice.pick(2);
        let locked = dice.pick(3);
        for s in 0..springs {
            let mut color = [0u8; 3].map(|_| (dice.roll() * 255.0) as u8);
            color[locked] = 255;
            let delay = dice.roll() * 500.0 + s as f32 * 100.0;
            for dot in 0..2 {
                let mut vx = (dice.roll() - dice.roll()) * 10.0;
                let mut vy = -(14.0 + dice.roll() * 6.0);
                let life = 70 + dice.pick(30);
                let age = (ms - delay - dot as f32 * 5.0) / STEP_MS;
                if age < 0.0 || age as usize >= life {
                    continue;
                }
                let (mut x, mut y) = (x0, now.size.1);
                for _ in 0..age as usize {
                    x += vx;
                    y += vy;
                    vx *= 0.9;
                    if vy < 0.0 {
                        vy += 1.0;
                    }
                }
                // Dots twinkle once they stop rising.
                let mut alpha = effect.opacity;
                if vy >= 0.0 {
                    alpha *= Dice::new(&effect.id, ((f * 64 + s * 2 + dot) as u64) << 32 | now.frame() as u64)
                        .roll();
                }
                spark(canvas, (x, y), color, alpha, world);
            }
        }
    }
}

/// A bright dot with a soft glow.
fn spark(canvas: &mut Pixmap, (x, y): (f32, f32), [r, g, b]: [u8; 3], alpha: f32, world: Mat) {
    const GLOW: f32 = 11.0;
    let color = |a: f32| Color::from_rgba8(r, g, b, (a * alpha.clamp(0.0, 1.0) * 255.0) as u8);
    let shader = RadialGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y),
        GLOW,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, (alpha.clamp(0.0, 1.0) * 255.0) as u8)),
            GradientStop::new(0.3, color(0.95)),
            GradientStop::new(0.45, color(0.35)),
            GradientStop::new(1.0, color(0.0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    let (Some(shader), Some(path)) = (shader, PathBuilder::from_circle(x, y, GLOW)) else {
        return;
    };
    let paint = Paint {
        shader,
        anti_alias: true,
        ..Default::default()
    };
    canvas.fill_path(&path, &paint, FillRule::Winding, to_transform(world), None);
}

/// Colour matrix with an offset per channel, in 0–255 units.
type ColorMatrix = [[f32; 4]; 3];

/// The contrast, brightness and saturation steps of the original filter.
fn adjust(brightness: f32, contrast_step: f32, saturation: f32) -> ColorMatrix {
    const LUM: [f32; 3] = [0.3086, 0.6094, 0.082];
    let c = contrast_step * 127.0 + 127.0;
    let (gain, offset) = (c / 127.0, 0.5 * (127.0 - c) + brightness);
    let s = 1.0 + saturation / 100.0;
    std::array::from_fn(|row| {
        std::array::from_fn(|col| match col {
            3 => offset,
            _ => gain * (LUM[col] * (1.0 - s) + if row == col { s } else { 0.0 }),
        })
    })
}

fn color_matrix(kind: ScriptedEffect) -> Option<ColorMatrix> {
    match kind {
        ScriptedEffect::Grayscale => Some([[0.3, 0.59, 0.11, 0.0]; 3]),
        ScriptedEffect::Sepia => {
            let tint = [82.0, 61.0, 0.0];
            let mut m = adjust(0.0, 0.12, -90.0);
            for (row, add) in m.iter_mut().zip(tint) {
                row.iter_mut().for_each(|v| *v *= 0.6);
                row[3] += add;
            }
            Some(m)
        }
        ScriptedEffect::DoubleRedAlert => {
            let mut m = adjust(-50.0, 1.0, -100.0);
            m[1] = [0.0; 4];
            m[2] = [0.0; 4];
            Some(m)
        }
        _ => None,
    }
}

/// Recolour the finished picture if `effect` is one of the colour effects.
pub fn recolor(canvas: &mut Pixmap, effect: &EffectObject) {
    let Some(m) = effect.scripted().and_then(color_matrix) else {
        return;
    };
    for px in canvas.data_mut().chunks_exact_mut(4) {
        // Colours are stored multiplied by alpha, so offsets scale with it.
        let a = px[3] as f32;
        let [r, g, b] = [px[0] as f32, px[1] as f32, px[2] as f32];
        for (out, row) in px[..3].iter_mut().zip(&m) {
            let v = row[0] * r + row[1] * g + row[2] * b + row[3] * a / 255.0;
            *out = v.clamp(0.0, a) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(kind: ScriptedEffect) -> EffectObject {
        EffectObject {
            id: "fx".into(),
            asset_id: kind.id().into(),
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
        }
    }

    fn at(frame: i64) -> Moment {
        Moment {
            t: frame as f32 / FPS,
            scene_duration: 2.0,
            size: (550.0, 310.0),
        }
    }

    #[test]
    fn earthquakes_jolt_every_frame_and_settle_on_the_last() {
        let quake = effect(ScriptedEffect::Earthquake);
        let moves: Vec<Mat> = (0..47).map(|f| scene_motion(&quake, at(f)).unwrap()).collect();
        for m in &moves {
            assert_eq!((m.a, m.d), (1.05, 1.05));
            // -20 to 0, plus what growing from the canvas corner adds.
            assert!((-17.7..=2.4).contains(&m.tx), "{}", m.tx);
            assert!((-17.8..=2.4).contains(&m.ty), "{}", m.ty);
        }
        let still = moves.windows(2).filter(|w| w[0].tx == w[1].tx && w[0].ty == w[1].ty).count();
        assert!(still <= 2, "{still} frames stood still");
        assert!(scene_motion(&quake, at(47)).is_none());
        // The same frame always looks the same.
        assert_eq!(scene_motion(&quake, at(5)).unwrap().tx, moves[5].tx);
    }

    #[test]
    fn rides_stay_within_the_original_limit() {
        for kind in [ScriptedEffect::Hovering, ScriptedEffect::BumpyRide] {
            let e = effect(kind);
            let long = |f: i64| Moment { scene_duration: 20.0, ..at(f) };
            let ys: Vec<f32> = (0..400).map(|f| scene_motion(&e, long(f)).unwrap().ty).collect();
            assert!(ys.iter().all(|y| y.abs() <= 8.8501));
            assert!(ys.iter().any(|y| y.abs() > 2.0));
        }
    }

    #[test]
    fn fades_reach_both_ends() {
        let (fade_in, fade_out) = (effect(ScriptedEffect::FadeIn), effect(ScriptedEffect::FadeOut));
        let light = |e: &EffectObject, f: i64| {
            let mut px = Pixmap::new(2, 2).unwrap();
            px.fill(Color::WHITE);
            draw(&mut px, e, at(f), Mat::IDENTITY);
            px.pixel(0, 0).unwrap().red()
        };
        assert!(light(&fade_in, 0) < 20 && light(&fade_in, 47) == 255);
        assert!(light(&fade_out, 0) > 235 && light(&fade_out, 47) == 0);
        assert!((100..155).contains(&light(&fade_in, 23)));
    }

    #[test]
    fn color_effects_match_the_original_formulas() {
        let painted = |kind, rgb: [u8; 3]| {
            let mut px = Pixmap::new(1, 1).unwrap();
            px.fill(Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255));
            recolor(&mut px, &effect(kind));
            let p = px.pixel(0, 0).unwrap();
            [p.red(), p.green(), p.blue()]
        };
        assert_eq!(painted(ScriptedEffect::Grayscale, [255, 0, 0]), [76; 3]);
        let [r, g, b] = painted(ScriptedEffect::Sepia, [128, 128, 128]);
        assert!(r > g && g > b && b > 60, "{r} {g} {b}");
        let [r, g, b] = painted(ScriptedEffect::DoubleRedAlert, [200, 200, 200]);
        assert!(r > 200 && g == 0 && b == 0, "{r} {g} {b}");
        assert_eq!(painted(ScriptedEffect::Earthquake, [1, 2, 3]), [1, 2, 3]);
    }

    #[test]
    fn particles_light_up_and_are_repeatable() {
        for kind in [ScriptedEffect::Firework, ScriptedEffect::FireSpring] {
            let e = effect(kind);
            let shot = |f: i64| {
                let mut px = Pixmap::new(550, 310).unwrap();
                px.fill(Color::BLACK);
                draw(&mut px, &e, at(f), Mat::IDENTITY);
                px
            };
            let lit = shot(24).pixels().iter().filter(|p| p.red().max(p.green()).max(p.blue()) > 60).count();
            assert!(lit > 100, "{kind:?} lit {lit} pixels");
            assert!(shot(24).data() == shot(24).data());
            assert!(shot(24).data() != shot(25).data());
        }
    }
}
