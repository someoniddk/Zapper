//! Legacy movement timing and curved motion paths.
//!
//! These rules were read out of the original player, not guessed:
//!
//! * Movement is linear. There is no easing on actors, props or the camera.
//! * Frames are 1-based, so a scene of `n` frames finishes moving on frame `n`,
//!   which is displayed at `(n - 1) / 24` seconds.
//! * A `MotionPath` transition can shorten the movement to a window inside the
//!   scene; the object waits at the start and holds at the end.
//! * Transitions in section 6 ("whole scene") are skipped by the player's
//!   scheduler, which leaves the default: move for the entire scene.
//! * Three or more points form a Bezier spline. `assetMotion ver="2"` travels
//!   along it at constant speed.

use std::collections::BTreeMap;

use crate::xml::XmlNode;

use super::super::LEGACY_FPS;

const SECTION_BEFORE_NARRATION: i32 = 4;
const SECTION_WITH_NARRATION: i32 = 5;
const SECTION_AFTER_NARRATION: i32 = 1;

const TIMING_AFTER_NARRATION: i32 = 1;
const TIMING_ON_START: i32 = 2;
const TIMING_WITH_PREVIOUS: i32 = 3;

/// 1-based first and last frame of a movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionWindow {
    pub start: i32,
    pub end: i32,
}

impl MotionWindow {
    /// Clamp to a scene the way the player's motion cache does.
    fn clamped(self, total: i32) -> Self {
        let start = self.start.max(1);
        let end = if self.end < 1 || self.end <= start {
            total
        } else {
            self.end
        };
        Self { start, end }
    }

    /// Scene-local start and end times in seconds.
    pub fn seconds(self) -> (f32, f32) {
        (
            (self.start - 1) as f32 / LEGACY_FPS,
            (self.end - 1) as f32 / LEGACY_FPS,
        )
    }
}

/// Movement window covering a whole scene.
pub fn whole_scene(duration: f32) -> MotionWindow {
    let total = (duration * LEGACY_FPS).round() as i32;
    MotionWindow {
        start: 1,
        end: total.max(2),
    }
}

/// One scheduled transition. `parent` is `None` only for the root.
struct Node {
    parent: Option<usize>,
    start: i32,
    duration: i32,
}

impl Node {
    fn end(&self) -> i32 {
        self.start + self.duration - 1
    }
}

/// Resolve `<aTranList>` into movement windows keyed by asset id.
pub fn motion_windows(scene: &XmlNode, duration: f32) -> BTreeMap<String, MotionWindow> {
    let mut out = BTreeMap::new();
    let Some(list) = scene.child("aTranList") else {
        return out;
    };
    let total = (duration * LEGACY_FPS).round() as i32;
    let int = |n: &XmlNode, a: &str| -> i32 {
        n.attr(a)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .unwrap_or(0.0) as i32
    };

    let mut nodes = vec![Node {
        parent: None,
        start: 1,
        duration: 0,
    }];
    let mut base = 0usize;
    let sections = [
        None,
        Some(SECTION_BEFORE_NARRATION),
        Some(SECTION_WITH_NARRATION),
        Some(SECTION_AFTER_NARRATION),
    ];
    for section in sections {
        let group = base;
        let mut cursor = base;
        for t in list.children_named("aTran") {
            let own = t.attr("section").map(|_| int(t, "section"));
            if own != section {
                continue;
            }
            match int(t, "timing") {
                TIMING_WITH_PREVIOUS => {
                    if cursor != group {
                        cursor = nodes[cursor].parent.unwrap_or(group);
                    }
                }
                TIMING_ON_START => cursor = group,
                TIMING_AFTER_NARRATION if section.is_none() => cursor = group,
                _ => {}
            }
            let parent = &nodes[cursor];
            let start = parent.start + parent.duration + int(t, "delay");
            nodes.push(Node {
                parent: Some(cursor),
                start,
                duration: int(t, "duration"),
            });
            cursor = nodes.len() - 1;
            // Later sections begin after whichever transition finishes last.
            if section.is_some() && nodes[cursor].end() > nodes[base].end() {
                base = cursor;
            }
            if t.attr("type") == Some("MotionPath") {
                if let Some(target) = t.attr("target") {
                    let window = MotionWindow {
                        start,
                        end: nodes[cursor].end(),
                    };
                    out.insert(target.to_string(), window.clamped(total));
                }
            }
        }
    }
    out
}

type Point = (f32, f32);

fn cubic(p: &[Point; 4], t: f32) -> Point {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (
        a * p[0].0 + b * p[1].0 + c * p[2].0 + d * p[3].0,
        a * p[0].1 + b * p[1].1 + c * p[2].1 + d * p[3].1,
    )
}

/// Spline through every authored point, matching the original control cage.
pub struct Spline {
    segments: Vec<[Point; 4]>,
    /// Normalised arc length at `i / STEPS`.
    lengths: Vec<f32>,
}

impl Spline {
    const STEPS: usize = 1000;

    /// `points` needs three or more entries.
    pub fn new(points: &[Point], tension: f32) -> Option<Self> {
        let n = points.len();
        if n < 3 {
            return None;
        }
        // Incoming and outgoing handles at each interior knot.
        let mut handles = vec![(points[0], points[0]); n];
        for i in 1..n - 1 {
            let (prev, here, next) = (points[i - 1], points[i], points[i + 1]);
            let unit = |p: Point| {
                let (dx, dy) = (p.0 - here.0, p.1 - here.1);
                let len = dx.hypot(dy);
                if len > 1e-4 {
                    (dx / len, dy / len, len)
                } else {
                    (0.0, 0.0, 0.0)
                }
            };
            let (x1, y1, d1) = unit(prev);
            let (x2, y2, d2) = unit(next);
            let (ux, uy) = (x1 + x2, y1 + y2);
            let dist = ux.hypot(uy);
            handles[i] = if dist > 1e-4 {
                // The tangent is perpendicular to the corner's bisector.
                let (nx, ny) = (uy / dist, -ux / dist);
                let clockwise = (next.1 - prev.1) * (here.0 - prev.0)
                    > (here.1 - prev.1) * (next.0 - prev.0);
                let s = if clockwise { 1.0 } else { -1.0 };
                (
                    (
                        here.0 - s * tension * d1 * nx,
                        here.1 - s * tension * d1 * ny,
                    ),
                    (
                        here.0 + s * tension * d2 * nx,
                        here.1 + s * tension * d2 * ny,
                    ),
                )
            } else {
                (
                    (here.0 + tension * x1, here.1 + tension * y1),
                    (here.0 + tension * x2, here.1 + tension * y2),
                )
            };
        }
        // End segments mirror their inner handle across the chord's midline.
        let mirror = |a: Point, b: Point, h: Point| -> Point {
            let (mx, my) = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len2 = dx * dx + dy * dy;
            if len2 < 1e-6 {
                return a;
            }
            let k = 2.0 * ((h.0 - mx) * dx + (h.1 - my) * dy) / len2;
            (h.0 - k * dx, h.1 - k * dy)
        };
        let mut segments = Vec::with_capacity(n - 1);
        for i in 0..n - 1 {
            let (a, b) = (points[i], points[i + 1]);
            let out_handle = if i == 0 {
                mirror(a, b, handles[1].0)
            } else {
                handles[i].1
            };
            let in_handle = if i == n - 2 {
                mirror(a, b, handles[n - 2].1)
            } else {
                handles[i + 1].0
            };
            segments.push([a, out_handle, in_handle, b]);
        }

        let mut spline = Self {
            segments,
            lengths: Vec::new(),
        };
        let mut total = 0.0f32;
        let mut last = spline.raw(0.0);
        let mut lengths = vec![0.0];
        for i in 1..=Self::STEPS {
            let p = spline.raw(i as f32 / Self::STEPS as f32);
            total += (p.0 - last.0).hypot(p.1 - last.1);
            lengths.push(total);
            last = p;
        }
        if total > 0.0 {
            for l in &mut lengths {
                *l /= total;
            }
        }
        spline.lengths = lengths;
        Some(spline)
    }

    fn raw(&self, t: f32) -> Point {
        let scaled = t.clamp(0.0, 1.0) * self.segments.len() as f32;
        let i = (scaled.floor() as usize).min(self.segments.len() - 1);
        cubic(&self.segments[i], scaled - i as f32)
    }

    pub fn at(&self, t: f32, constant_speed: bool) -> Point {
        let t = t.clamp(0.0, 1.0);
        if !constant_speed {
            return self.raw(t);
        }
        let i = self.lengths.partition_point(|l| *l < t).min(Self::STEPS);
        if i == 0 {
            return self.raw(0.0);
        }
        let (a, b) = (self.lengths[i - 1], self.lengths[i]);
        let f = if b > a { (t - a) / (b - a) } else { 0.0 };
        self.raw(((i - 1) as f32 + f) / Self::STEPS as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse_xml;

    fn windows(xml: &str, frames: f32) -> BTreeMap<String, MotionWindow> {
        motion_windows(&parse_xml(xml).unwrap(), frames / 24.0)
    }

    #[test]
    fn whole_scene_transitions_do_not_limit_movement() {
        // VIDEO2 scene 0: duration="24" is ignored because section is 6.
        let w = windows(
            r#"<scene><aTranList><aTran target="A" type="MotionPath" section="6" timing="3" duration="24" delay="0"/></aTranList></scene>"#,
            84.0,
        );
        assert!(w.is_empty());
        assert_eq!(whole_scene(84.0 / 24.0).seconds(), (0.0, 83.0 / 24.0));
    }

    #[test]
    fn sequences_and_parallel_transitions() {
        let w = windows(
            r#"<scene><aTranList>
            <aTran target="A" type="MotionPath" timing="0" duration="24" delay="0"/>
            <aTran target="B" type="MotionPath" timing="0" duration="12" delay="6"/>
            <aTran target="C" type="MotionPath" timing="3" duration="10" delay="0"/>
            <aTran target="D" type="MotionPath" timing="2" duration="5" delay="0"/>
            </aTranList></scene>"#,
            100.0,
        );
        assert_eq!(w["A"], MotionWindow { start: 1, end: 24 });
        assert_eq!(w["B"], MotionWindow { start: 31, end: 42 });
        assert_eq!(w["C"], MotionWindow { start: 25, end: 34 });
        assert_eq!(w["D"], MotionWindow { start: 1, end: 5 });
    }

    #[test]
    fn spline_passes_through_points_at_constant_speed() {
        let pts = [(0.0, 0.0), (100.0, 80.0), (150.0, 0.0), (400.0, 20.0)];
        let s = Spline::new(&pts, 0.3).unwrap();
        for (i, p) in pts.iter().enumerate() {
            let q = s.at(i as f32 / 3.0, false);
            assert!((p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01);
        }
        let step = |i: usize| {
            let (a, b) = (s.at(i as f32 / 50.0, true), s.at((i + 1) as f32 / 50.0, true));
            (a.0 - b.0).hypot(a.1 - b.1)
        };
        let mean = (0..50).map(step).sum::<f32>() / 50.0;
        assert!((0..50).all(|i| (step(i) - mean).abs() < mean * 0.1));
    }

    #[test]
    fn straight_three_point_path_stays_straight() {
        let s = Spline::new(&[(0.0, 5.0), (50.0, 5.0), (100.0, 5.0)], 0.3).unwrap();
        for i in 0..=20 {
            let p = s.at(i as f32 / 20.0, true);
            assert!((p.1 - 5.0).abs() < 0.01 && (p.0 - i as f32 * 5.0).abs() < 0.6);
        }
    }
}
