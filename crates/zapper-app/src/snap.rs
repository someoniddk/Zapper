//! Snapping while something is dragged over the stage: to the edges and middles
//! of other objects, to equal gaps between them, and to the screen's edges,
//! middle and thirds. The rules are those of the classic editor.

use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};

/// How close an edge has to come, in points of the window.
pub const REACH: f32 = 6.0;

/// What a line belongs to; each kind has its own colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Object,
    /// Edges and middle of the screen.
    Screen,
    /// A third of the screen, where pictures look balanced.
    Third,
    /// Where the object was before the drag.
    Before,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    at: f32,
    of: Rect,
    kind: Kind,
}

/// Everything an object can snap to. Made once, when the drag begins.
#[derive(Clone, Debug, Default)]
pub struct Targets {
    boxes: Vec<Rect>,
    /// Lefts, rights and middles; tops, bottoms and middles.
    first: [Vec<Target>; 2],
    last: [Vec<Target>; 2],
    middle: [Vec<Target>; 2],
}

/// What the object snapped to, for drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapped {
    pub by: Vec2,
    moved: Option<Rect>,
    lines: [Option<(f32, Rect, Kind)>; 2],
    /// Three boxes with equal gaps between them, in order.
    gaps: [Option<[Rect; 3]>; 2],
}

fn low(r: &Rect, axis: usize) -> f32 {
    if axis == 0 { r.left() } else { r.top() }
}

fn high(r: &Rect, axis: usize) -> f32 {
    if axis == 0 { r.right() } else { r.bottom() }
}

fn mid(r: &Rect, axis: usize) -> f32 {
    (low(r, axis) + high(r, axis)) * 0.5
}

/// Whether two boxes are beside each other, seen along an axis.
fn beside(a: &Rect, b: &Rect, axis: usize) -> bool {
    let other = 1 - axis;
    low(a, other) < high(b, other) && low(b, other) < high(a, other)
}

/// The smallest distance found so far on one axis.
struct Best {
    by: f32,
    reach: f32,
}

impl Best {
    fn try_for(&mut self, target: f32, now: f32) -> bool {
        let by = target - now;
        let better = by.abs() < self.by.abs() && by.abs() < self.reach;
        if better {
            self.by = by;
        }
        better
    }

    fn found(&self) -> f32 {
        if self.by.abs() < self.reach { self.by } else { 0.0 }
    }
}

impl Targets {
    pub fn add_box(&mut self, of: Rect, kind: Kind) {
        if !of.is_finite() || !of.is_positive() {
            return;
        }
        self.boxes.push(of);
        for axis in 0..2 {
            self.first[axis].push(Target { at: low(&of, axis), of, kind });
            self.last[axis].push(Target { at: high(&of, axis), of, kind });
        }
        self.add_middle(of.center(), of, kind);
    }

    pub fn add_middle(&mut self, at: Pos2, of: Rect, kind: Kind) {
        self.middle[0].push(Target { at: at.x, of, kind });
        self.middle[1].push(Target { at: at.y, of, kind });
    }

    pub fn add_screen(&mut self, screen: Rect) {
        self.add_box(screen, Kind::Screen);
        for at in thirds(screen) {
            self.add_middle(at, screen, Kind::Third);
        }
    }

    /// Where a dragged box lands, coming within `reach` of something.
    pub fn snap(&self, moving: Rect, reach: f32) -> Snapped {
        let mut out = Snapped::default();
        for axis in 0..2 {
            let mut best = Best { by: f32::INFINITY, reach };
            let sides = [
                (&self.first[axis], low(&moving, axis)),
                (&self.last[axis], high(&moving, axis)),
                (&self.middle[axis], mid(&moving, axis)),
            ];
            for (targets, now) in sides {
                for t in targets {
                    if best.try_for(t.at, now) {
                        out.lines[axis] = Some((t.at, t.of, t.kind));
                    }
                }
            }
            for (i, a) in self.boxes.iter().enumerate() {
                for b in &self.boxes[i + 1..] {
                    if equal_gap(a, b, &moving, axis, &mut best) {
                        out.lines[axis] = None;
                        out.gaps[axis] = Some([*a, *b, moving]);
                    }
                }
            }
            out.by[axis] = best.found();
        }
        let moved = moving.translate(out.by);
        out.moved = Some(moved);
        for (axis, gap) in out.gaps.iter_mut().enumerate() {
            if let Some(three) = gap {
                three[2] = moved;
                three.sort_by(|a, b| low(a, axis).total_cmp(&low(b, axis)));
            }
        }
        out
    }
}

/// Try to put a box before, between or after two others, with the same gap.
fn equal_gap(a: &Rect, b: &Rect, moving: &Rect, axis: usize, best: &mut Best) -> bool {
    let (a, b) = if low(b, axis) < low(a, axis) { (b, a) } else { (a, b) };
    let gap = low(b, axis) - high(a, axis);
    if gap <= 0.0 || !beside(a, b, axis) {
        return false;
    }
    let mut hit = false;
    if beside(a, moving, axis) {
        hit |= best.try_for(low(a, axis) - gap, high(moving, axis));
    }
    let size = high(moving, axis) - low(moving, axis);
    if gap > size && beside(a, moving, axis) && beside(b, moving, axis) {
        hit |= best.try_for((high(a, axis) + low(b, axis)) * 0.5, mid(moving, axis));
    }
    if beside(b, moving, axis) {
        hit |= best.try_for(high(b, axis) + gap, low(moving, axis));
    }
    hit
}

fn thirds(r: Rect) -> [Pos2; 4] {
    [(1.0, 1.0), (2.0, 1.0), (1.0, 2.0), (2.0, 2.0)]
        .map(|(x, y)| r.min + Vec2::new(r.width() * x, r.height() * y) / 3.0)
}

fn color(kind: Kind) -> Color32 {
    match kind {
        Kind::Object => Color32::from_rgb(158, 214, 62),
        Kind::Screen | Kind::Third => Color32::from_rgb(88, 170, 255),
        Kind::Before => Color32::from_rgb(190, 196, 208),
    }
}

impl Snapped {
    #[cfg(test)]
    pub fn kinds(&self) -> [Option<Kind>; 2] {
        self.lines.map(|l| l.map(|l| l.2))
    }

    /// Draw the guides. `place` converts from the scene to the window.
    pub fn paint(&self, painter: &Painter, place: impl Fn(Pos2) -> Pos2) {
        let Some(moved) = self.moved else { return };
        // A dark edge keeps a guide readable on every background.
        let line = |a: Pos2, b: Pos2, color: Color32| {
            painter.line_segment([a, b], Stroke::new(3.0_f32, Color32::from_black_alpha(80)));
            painter.line_segment([a, b], Stroke::new(1.3_f32, color));
        };
        let cross = |at: Pos2, color: Color32| {
            let at = place(at);
            line(at - Vec2::X * 15.0, at + Vec2::X * 15.0, color);
            line(at - Vec2::Y * 15.0, at + Vec2::Y * 15.0, color);
        };
        if let Some((x, of, kind)) = self.lines[0] {
            let (top, bottom) = (moved.top().min(of.top()), moved.bottom().max(of.bottom()));
            line(place(Pos2::new(x, top)), place(Pos2::new(x, bottom)), color(kind));
        }
        if let Some((y, of, kind)) = self.lines[1] {
            let (left, right) = (moved.left().min(of.left()), moved.right().max(of.right()));
            line(place(Pos2::new(left, y)), place(Pos2::new(right, y)), color(kind));
        }
        let mut marked = Vec::new();
        for (_, of, kind) in self.lines.iter().flatten() {
            if marked.contains(kind) {
                continue;
            }
            marked.push(*kind);
            match kind {
                Kind::Third => thirds(*of).into_iter().for_each(|p| cross(p, color(*kind))),
                Kind::Screen | Kind::Before => cross(of.center(), color(*kind)),
                Kind::Object => {}
            }
        }
        for (axis, gap) in self.gaps.iter().enumerate() {
            for pair in gap.iter().flat_map(|three| three.windows(2)) {
                gap_mark(&line, painter, &place, &pair[0], &pair[1], axis);
            }
        }
    }
}

/// An arrow across the gap between two boxes, with its length.
fn gap_mark(
    line: &impl Fn(Pos2, Pos2, Color32),
    painter: &Painter,
    place: &impl Fn(Pos2) -> Pos2,
    a: &Rect,
    b: &Rect,
    axis: usize,
) {
    let other = 1 - axis;
    let level = (low(a, other).max(low(b, other)) + high(a, other).min(high(b, other))) * 0.5;
    let (from, to) = (high(a, axis), low(b, axis));
    let at = |along: f32| if axis == 0 { Pos2::new(along, level) } else { Pos2::new(level, along) };
    let (p, q) = (place(at(from)), place(at(to)));
    let (along, across) = if axis == 0 { (Vec2::X, Vec2::Y) } else { (Vec2::Y, Vec2::X) };
    let green = color(Kind::Object);
    for (end, inward) in [(p, along), (q, -along)] {
        line(end - across * 9.0, end + across * 9.0, green);
        if p.distance(q) > 12.0 {
            line(end, end + inward * 5.0 + across * 3.0, green);
            line(end, end + inward * 5.0 - across * 3.0, green);
        }
    }
    line(p, q, green);
    if p.distance(q) > 12.0 {
        let text = painter.layout_no_wrap(format!("{:.0}", to - from), FontId::proportional(11.0), Color32::WHITE);
        let middle = p + (q - p) * 0.5 + if axis == 0 { Vec2::new(0.0, -12.0) } else { Vec2::new(14.0, 0.0) };
        let plate = Align2::CENTER_CENTER.anchor_size(middle, text.size());
        painter.rect_filled(plate.expand2(Vec2::new(4.0, 1.0)), 3.0, Color32::from_rgb(66, 96, 18));
        painter.galley(plate.min, text, Color32::WHITE);
    }
}

/// The upright box around four corners.
pub fn around(corners: &[(f32, f32); 4]) -> Rect {
    Rect::from_points(&corners.map(|(x, y)| egui::pos2(x, y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, h))
    }

    #[test]
    fn feet_line_up_with_the_feet_next_to_them() {
        let mut t = Targets::default();
        t.add_box(rect(100.0, 100.0, 60.0, 150.0), Kind::Object);
        let s = t.snap(rect(300.0, 147.0, 50.0, 100.0), 5.0);
        assert_eq!(s.by, Vec2::new(0.0, 3.0));
        assert_eq!(s.kinds(), [None, Some(Kind::Object)]);
        // Too far away: nothing happens.
        assert_eq!(t.snap(rect(300.0, 137.0, 50.0, 100.0), 5.0).by, Vec2::ZERO);
    }

    #[test]
    fn the_middle_and_the_thirds_of_the_screen_attract() {
        let mut t = Targets::default();
        t.add_screen(rect(0.0, 0.0, 600.0, 300.0));
        let s = t.snap(rect(252.0, 60.0, 100.0, 77.0), 5.0);
        assert_eq!(s.by, Vec2::new(-2.0, 1.5));
        assert_eq!(s.kinds(), [Some(Kind::Screen), Some(Kind::Third)]);
    }

    #[test]
    fn three_in_a_row_get_equal_gaps() {
        let mut t = Targets::default();
        t.add_box(rect(0.0, 0.0, 50.0, 100.0), Kind::Object);
        t.add_box(rect(80.0, 10.0, 50.0, 100.0), Kind::Object);
        let after = t.snap(rect(163.0, 37.0, 41.0, 50.0), 5.0);
        assert_eq!(after.by.x, -3.0);
        assert!(after.gaps[0].is_some() && after.lines[0].is_none());
        let before = t.snap(rect(-74.0, 37.0, 41.0, 50.0), 5.0);
        assert_eq!(before.by.x, 3.0);
        // Between two that are far enough apart.
        let mut t = Targets::default();
        t.add_box(rect(0.0, 0.0, 50.0, 100.0), Kind::Object);
        t.add_box(rect(250.0, 0.0, 50.0, 100.0), Kind::Object);
        assert_eq!(t.snap(rect(128.0, 37.0, 41.0, 50.0), 5.0).by.x, 1.5);
        // Nothing beside them: no gap to keep.
        let mut t = Targets::default();
        t.add_box(rect(0.0, 0.0, 50.0, 100.0), Kind::Object);
        t.add_box(rect(80.0, 10.0, 50.0, 100.0), Kind::Object);
        assert_eq!(t.snap(rect(163.0, 400.0, 41.0, 50.0), 5.0).by.x, 0.0);
    }

    #[test]
    fn nothing_to_snap_to_is_fine() {
        let s = Targets::default().snap(rect(1.0, 2.0, 3.0, 4.0), 5.0);
        assert_eq!(s.by, Vec2::ZERO);
        let mut t = Targets::default();
        t.add_box(Rect::NOTHING, Kind::Object);
        assert_eq!(t.snap(rect(1.0, 2.0, 3.0, 4.0), 5.0).by, Vec2::ZERO);
    }
}
