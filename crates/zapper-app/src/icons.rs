//! The editor's icons, drawn as lines so they stay sharp at every size.

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Vec2};

use crate::theme::{self, MUTED};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Background,
    Character,
    Prop,
    Text,
    Sound,
    Effect,
    Import,
    Copy,
    Paste,
    Undo,
    Redo,
    Gear,
    Movement,
    Flip,
    Forward,
    Backward,
    Trash,
    Close,
    Plus,
    Search,
    Camera,
    Film,
    Mic,
    Upload,
    Library,
    Speak,
    Play,
    Pause,
    Volume,
    Muted,
    Eye,
    Down,
    Pencil,
    Minus,
    Swap,
    Save,
    ZoomIn,
    ZoomOut,
    Move,
    None,
    // Arrows: plain ones, and solid ones for moving.
    Left,
    Right,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Wider,
    Narrower,
    Taller,
    Shorter,
    TurnLeft,
    TurnRight,
    // The parts of a character.
    Figure,
    Shirt,
    Trousers,
    Hand,
    Cape,
    Shoe,
    Face,
    Hair,
    Beard,
    Lips,
    Ear,
    Mustache,
    Brow,
    Nose,
    Glasses,
    Extras,
    Lock,
    Unlock,
    Layers,
}

struct Pen<'a> {
    painter: &'a Painter,
    rect: Rect,
    color: Color32,
    width: f32,
}

impl Pen<'_> {
    /// Icons are designed on a 24 × 24 grid.
    fn at(&self, (x, y): (f32, f32)) -> Pos2 {
        self.rect.min + Vec2::new(x, y) * (self.rect.width() / 24.0)
    }

    fn size(&self, v: f32) -> f32 {
        v * self.rect.width() / 24.0
    }

    fn stroke(&self) -> Stroke {
        Stroke::new(self.size(self.width), self.color)
    }

    fn line(&self, points: &[(f32, f32)]) {
        let points: Vec<Pos2> = points.iter().map(|p| self.at(*p)).collect();
        for p in &points {
            // Rounded joints and ends.
            self.painter
                .circle_filled(*p, self.size(self.width) * 0.5, self.color);
        }
        self.painter.add(Shape::line(points, self.stroke()));
    }

    fn fill(&self, points: &[(f32, f32)]) {
        let points = points.iter().map(|p| self.at(*p)).collect();
        self.painter
            .add(Shape::convex_polygon(points, self.color, Stroke::NONE));
    }

    fn circle(&self, center: (f32, f32), radius: f32) {
        self.painter
            .circle_stroke(self.at(center), self.size(radius), self.stroke());
    }

    fn dot(&self, center: (f32, f32), radius: f32) {
        self.painter
            .circle_filled(self.at(center), self.size(radius), self.color);
    }

    fn frame(&self, min: (f32, f32), max: (f32, f32)) {
        self.painter.rect_stroke(
            Rect::from_min_max(self.at(min), self.at(max)),
            self.size(1.5),
            self.stroke(),
            egui::StrokeKind::Middle,
        );
    }

    fn block(&self, min: (f32, f32), max: (f32, f32)) {
        self.painter.rect_filled(
            Rect::from_min_max(self.at(min), self.at(max)),
            self.size(1.0),
            self.color,
        );
    }

    /// Part of a circle, in degrees clockwise from the right.
    fn arc(&self, (x, y): (f32, f32), radius: f32, from: f32, to: f32) {
        let points: Vec<(f32, f32)> = (0..=14)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / 14.0).to_radians();
                (x + radius * a.cos(), y + radius * a.sin())
            })
            .collect();
        self.line(&points);
    }

    fn speaker(&self) {
        self.block((3.5, 9.0), (7.0, 15.0));
        self.fill(&[(6.5, 9.5), (12.0, 5.0), (12.0, 19.0), (6.5, 14.5)]);
    }

    fn eye(&self) {
        self.line(&[
            (2.5, 12.0), (5.0, 8.6), (8.4, 6.6), (12.0, 6.0), (15.6, 6.6), (19.0, 8.6),
            (21.5, 12.0), (19.0, 15.4), (15.6, 17.4), (12.0, 18.0), (8.4, 17.4), (5.0, 15.4),
            (2.5, 12.0),
        ]);
        self.dot((12.0, 12.0), 3.0);
    }
}

/// Draw `icon` centred in `rect`.
pub fn paint(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height());
    let p = Pen {
        painter,
        rect: Rect::from_center_size(rect.center(), Vec2::splat(side)),
        color,
        width: 1.8,
    };
    match icon {
        Icon::Background => {
            p.frame((2.5, 4.5), (21.5, 19.5));
            p.fill(&[(5.0, 17.0), (9.5, 10.5), (14.0, 17.0)]);
            p.fill(&[(11.5, 17.0), (15.5, 12.0), (19.0, 17.0)]);
            p.dot((16.5, 8.7), 1.6);
        }
        Icon::Character => {
            p.dot((12.0, 4.2), 2.5);
            p.block((9.2, 7.6), (14.8, 15.0));
            p.line(&[(8.2, 8.8), (5.4, 12.4), (8.0, 14.6)]);
            p.line(&[(15.8, 8.8), (18.6, 12.4), (16.0, 14.6)]);
            p.line(&[(10.4, 15.0), (10.0, 21.8)]);
            p.line(&[(13.6, 15.0), (14.0, 21.8)]);
        }
        Icon::Prop => {
            p.frame((6.5, 2.5), (17.5, 21.5));
            p.line(&[(6.5, 17.2), (17.5, 17.2)]);
            p.dot((12.0, 19.4), 1.0);
        }
        Icon::Text => {
            p.painter
                .rect_filled(Rect::from_min_max(p.at((2.5, 3.5)), p.at((21.5, 17.0))), p.size(6.0), color);
            p.fill(&[(8.0, 16.0), (14.0, 16.0), (8.5, 21.5)]);
            let paper = Pen { color: theme::PANEL, width: 2.0, ..p };
            paper.line(&[(8.5, 7.0), (15.5, 7.0)]);
            paper.line(&[(12.0, 7.0), (12.0, 13.5)]);
        }
        Icon::Sound => {
            p.line(&[(9.0, 18.0), (9.0, 5.0), (19.5, 3.0), (19.5, 15.5)]);
            p.line(&[(9.0, 8.5), (19.5, 6.5)]);
            p.dot((6.6, 18.3), 2.7);
            p.dot((17.1, 15.8), 2.7);
        }
        Icon::Effect => {
            for (x, y, r) in [(10.0, 13.0, 8.5), (18.8, 5.6, 4.2)] {
                let k = r * 0.22;
                // A four-pointed star is two thin diamonds.
                p.fill(&[(x, y - r), (x + k, y), (x, y + r), (x - k, y)]);
                p.fill(&[(x - r, y), (x, y - k), (x + r, y), (x, y + k)]);
            }
        }
        Icon::Import => {
            p.line(&[
                (7.5, 17.5), (5.0, 17.0), (2.8, 14.6), (3.2, 11.4), (5.6, 9.6), (7.6, 6.2),
                (11.2, 4.6), (15.0, 5.4), (17.2, 8.4), (20.0, 9.8), (21.4, 12.6), (20.2, 15.8),
                (16.5, 17.5),
            ]);
            p.line(&[(12.0, 20.5), (12.0, 11.0)]);
            p.line(&[(8.8, 14.0), (12.0, 10.8), (15.2, 14.0)]);
        }
        Icon::Copy | Icon::Library => {
            p.frame((8.5, 7.5), (19.5, 21.0));
            p.line(&[(5.0, 16.5), (5.0, 3.0), (15.5, 3.0)]);
            if icon == Icon::Library {
                p.line(&[(11.5, 12.0), (16.5, 12.0)]);
                p.line(&[(11.5, 16.0), (16.5, 16.0)]);
            }
        }
        Icon::Paste => {
            p.frame((4.5, 4.5), (19.5, 21.0));
            p.block((8.5, 2.5), (15.5, 6.8));
            p.line(&[(8.0, 11.5), (16.0, 11.5)]);
            p.line(&[(8.0, 15.5), (16.0, 15.5)]);
        }
        Icon::Undo | Icon::Redo => {
            let x = |v: f32| if icon == Icon::Undo { v } else { 24.0 - v };
            p.line(&[(x(8.5), 4.0), (x(3.5), 9.0), (x(8.5), 14.0)]);
            p.line(&[
                (x(3.5), 9.0), (x(14.0), 9.0), (x(18.0), 10.6), (x(20.0), 14.0), (x(19.4), 17.6),
                (x(17.0), 20.0),
            ]);
        }
        Icon::Gear => {
            p.circle((12.0, 12.0), 5.2);
            for i in 0..8 {
                let (s, c) = (i as f32 * 45.0).to_radians().sin_cos();
                let at = |r: f32| (12.0 + c * r, 12.0 + s * r);
                Pen { width: 3.4, ..p }.line(&[at(7.2), at(8.8)]);
            }
        }
        Icon::Movement => {
            p.line(&[(12.0, 5.5), (4.5, 5.5), (4.5, 20.0), (18.5, 20.0), (18.5, 12.5)]);
            p.line(&[(9.0, 15.5), (19.5, 4.5)]);
            p.line(&[(14.0, 3.8), (20.2, 3.8), (20.2, 10.0)]);
        }
        Icon::Flip => {
            p.fill(&[(2.5, 18.0), (10.0, 18.0), (10.0, 5.0)]);
            p.line(&[(14.0, 18.0), (21.5, 18.0), (14.0, 5.0), (14.0, 18.0)]);
        }
        Icon::Forward => {
            p.frame((3.0, 3.0), (14.0, 14.0));
            p.block((9.0, 9.0), (21.0, 21.0));
        }
        Icon::Backward => {
            p.block((3.0, 3.0), (14.0, 14.0));
            p.line(&[(17.5, 9.5), (21.0, 9.5), (21.0, 21.0), (9.5, 21.0), (9.5, 17.5)]);
        }
        Icon::Trash => {
            p.line(&[(4.5, 6.5), (19.5, 6.5)]);
            p.line(&[(9.5, 6.0), (9.5, 3.5), (14.5, 3.5), (14.5, 6.0)]);
            p.line(&[(6.2, 7.0), (7.4, 21.0), (16.6, 21.0), (17.8, 7.0)]);
            p.line(&[(10.2, 10.5), (10.4, 17.5)]);
            p.line(&[(13.8, 10.5), (13.6, 17.5)]);
        }
        Icon::Lock | Icon::Unlock => {
            p.line(&[(5.5, 11.0), (18.5, 11.0), (18.5, 20.5), (5.5, 20.5), (5.5, 11.0)]);
            p.line(&[(12.0, 14.5), (12.0, 17.0)]);
            let left = if icon == Icon::Lock { 11.0 } else { 8.5 };
            let shackle = [(8.5, 7.5), (9.6, 5.0), (12.0, 4.0), (14.4, 5.0), (15.5, 7.5)];
            if icon == Icon::Lock {
                let mut line = vec![(8.5, left)];
                line.extend(shackle);
                line.push((15.5, 11.0));
                p.line(&line);
            } else {
                // Open: the shackle swings up on its right side.
                let up: Vec<(f32, f32)> = shackle.iter().map(|(x, y)| (x + 3.0, y - 1.5)).collect();
                let mut line = vec![(11.5, left - 1.5)];
                line.extend(up);
                line.push((18.5, 11.0));
                p.line(&line);
            }
        }
        Icon::Layers => {
            p.line(&[(12.0, 3.5), (20.5, 8.0), (12.0, 12.5), (3.5, 8.0), (12.0, 3.5)]);
            p.line(&[(3.5, 12.0), (12.0, 16.5), (20.5, 12.0)]);
            p.line(&[(3.5, 16.0), (12.0, 20.5), (20.5, 16.0)]);
        }
        Icon::Close => {
            p.line(&[(5.5, 5.5), (18.5, 18.5)]);
            p.line(&[(18.5, 5.5), (5.5, 18.5)]);
        }
        Icon::Plus => {
            let p = Pen { width: 3.0, ..p };
            p.line(&[(12.0, 5.0), (12.0, 19.0)]);
            p.line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Search => {
            p.circle((10.0, 10.0), 6.0);
            p.line(&[(14.5, 14.5), (20.5, 20.5)]);
        }
        Icon::Camera => {
            p.block((2.5, 7.0), (21.5, 19.5));
            p.block((8.0, 4.5), (16.0, 8.0));
            Pen { color: theme::PANEL, ..p }.dot((12.0, 13.2), 4.4);
            p.dot((12.0, 13.2), 2.4);
        }
        Icon::Film => {
            p.block((2.5, 7.0), (15.0, 17.0));
            p.fill(&[(16.0, 12.0), (21.5, 7.5), (21.5, 16.5)]);
        }
        Icon::Mic => {
            p.painter
                .rect_filled(Rect::from_min_max(p.at((8.8, 2.5)), p.at((15.2, 14.0))), p.size(3.2), color);
            p.arc((12.0, 11.0), 6.6, 0.0, 180.0);
            p.line(&[(12.0, 17.8), (12.0, 21.3)]);
            p.line(&[(8.5, 21.3), (15.5, 21.3)]);
        }
        Icon::Upload => {
            p.line(&[(12.0, 15.5), (12.0, 4.0)]);
            p.line(&[(7.5, 8.5), (12.0, 4.0), (16.5, 8.5)]);
            p.line(&[(4.0, 14.5), (4.0, 20.0), (20.0, 20.0), (20.0, 14.5)]);
        }
        Icon::Speak => {
            p.frame((3.0, 3.0), (15.5, 20.5));
            for y in [7.5, 11.5, 15.5] {
                p.line(&[(6.2, y), (if y > 12.0 { 9.0 } else { 12.2 }, y)]);
            }
            p.arc((13.5, 16.0), 5.0, -50.0, 50.0);
            p.arc((13.5, 16.0), 8.5, -45.0, 45.0);
        }
        Icon::Play => p.fill(&[(7.0, 4.0), (20.0, 12.0), (7.0, 20.0)]),
        Icon::Pause => {
            p.block((6.0, 4.5), (10.2, 19.5));
            p.block((13.8, 4.5), (18.0, 19.5));
        }
        Icon::Volume => {
            p.speaker();
            p.arc((12.0, 12.0), 4.6, -45.0, 45.0);
            p.arc((12.0, 12.0), 8.4, -45.0, 45.0);
        }
        Icon::Muted => {
            p.speaker();
            p.line(&[(15.5, 9.0), (21.0, 15.0)]);
            p.line(&[(21.0, 9.0), (15.5, 15.0)]);
        }
        Icon::Eye => p.eye(),
        Icon::Down => p.line(&[(5.5, 9.0), (12.0, 15.5), (18.5, 9.0)]),
        Icon::Pencil => {
            p.line(&[(4.0, 20.0), (5.2, 15.2), (16.2, 4.2), (19.8, 7.8), (8.8, 18.8), (4.0, 20.0)]);
            p.line(&[(13.6, 6.8), (17.2, 10.4)]);
        }
        Icon::Swap => {
            p.circle((12.0, 8.0), 3.2);
            p.line(&[(6.0, 18.5), (7.0, 14.8), (9.6, 13.2), (14.4, 13.2), (17.0, 14.8), (18.0, 18.5)]);
            p.line(&[(2.5, 11.0), (2.5, 4.0), (6.5, 4.0)]);
            p.fill(&[(6.0, 1.2), (9.2, 4.0), (6.0, 6.8)]);
            p.line(&[(21.5, 13.0), (21.5, 21.0), (17.5, 21.0)]);
            p.fill(&[(18.0, 18.2), (14.8, 21.0), (18.0, 23.8)]);
        }
        Icon::Minus => Pen { width: 3.0, ..p }.line(&[(5.0, 12.0), (19.0, 12.0)]),
        Icon::Save => {
            p.block((3.5, 3.5), (20.5, 20.5));
            let hole = Pen { color: theme::PANEL, ..p };
            hole.block((7.0, 13.0), (17.0, 20.5));
            hole.block((8.0, 3.5), (14.5, 8.0));
        }
        Icon::ZoomIn | Icon::ZoomOut => {
            p.circle((14.0, 10.0), 6.5);
            p.line(&[(9.2, 14.8), (3.5, 20.5)]);
            p.line(&[(11.2, 10.0), (16.8, 10.0)]);
            if icon == Icon::ZoomIn {
                p.line(&[(14.0, 7.2), (14.0, 12.8)]);
            }
        }
        Icon::Move => {
            for (x, y) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                let at = |far: f32, side: f32| (12.0 + x * far + y * side, 12.0 + y * far + x * side);
                p.line(&[at(3.0, 0.0), at(7.0, 0.0)]);
                p.fill(&[at(10.5, 0.0), at(6.5, 3.4), at(6.5, -3.4)]);
            }
        }
        Icon::None => {
            let p = Pen { width: 2.6, ..p };
            p.circle((12.0, 12.0), 8.5);
            p.line(&[(6.0, 6.0), (18.0, 18.0)]);
        }
        Icon::Left => p.line(&[(15.0, 4.5), (8.0, 12.0), (15.0, 19.5)]),
        Icon::Right => p.line(&[(9.0, 4.5), (16.0, 12.0), (9.0, 19.5)]),
        Icon::ArrowUp => p.fill(&[(12.0, 5.0), (20.0, 18.0), (4.0, 18.0)]),
        Icon::ArrowDown => p.fill(&[(4.0, 6.0), (20.0, 6.0), (12.0, 19.0)]),
        Icon::ArrowLeft => p.fill(&[(5.0, 12.0), (18.0, 4.0), (18.0, 20.0)]),
        Icon::ArrowRight => p.fill(&[(6.0, 4.0), (19.0, 12.0), (6.0, 20.0)]),
        Icon::Wider | Icon::Narrower | Icon::Taller | Icon::Shorter => {
            let up = matches!(icon, Icon::Taller | Icon::Shorter);
            let grow = matches!(icon, Icon::Wider | Icon::Taller);
            let turn = |x: f32, y: f32| if up { (y, x) } else { (x, y) };
            for side in [-1.0, 1.0] {
                let x = |v: f32| 12.0 + v * side;
                p.line(&[turn(x(1.5), 5.0), turn(x(1.5), 19.0)]);
                let (tip, back) = if grow { (10.5, 5.5) } else { (4.8, 9.8) };
                p.fill(&[turn(x(tip), 12.0), turn(x(back), 7.5), turn(x(back), 16.5)]);
            }
        }
        Icon::TurnLeft | Icon::TurnRight => {
            let m = |v: f32| if icon == Icon::TurnRight { v } else { 24.0 - v };
            let points: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let a = (170.0 + i as f32 * 250.0 / 16.0).to_radians();
                    (m(11.5 + 7.0 * a.cos()), 12.5 + 7.0 * a.sin())
                })
                .collect();
            Pen { width: 2.4, ..p }.line(&points);
            p.fill(&[(m(14.0), 12.0), (m(22.5), 12.0), (m(18.5), 18.0)]);
        }
        Icon::Figure => {
            p.circle((12.0, 6.0), 3.8);
            p.line(&[(5.0, 21.0), (5.8, 15.0), (8.5, 12.8), (15.5, 12.8), (18.2, 15.0), (19.0, 21.0)]);
        }
        Icon::Shirt => {
            p.block((7.2, 5.0), (16.8, 20.5));
            p.fill(&[(7.6, 4.8), (9.0, 12.0), (4.4, 12.6), (2.6, 8.4)]);
            p.fill(&[(16.4, 4.8), (21.4, 8.4), (19.6, 12.6), (15.0, 12.0)]);
        }
        Icon::Trousers => {
            p.block((7.0, 3.0), (17.0, 8.0));
            p.fill(&[(7.0, 6.0), (12.2, 6.0), (10.8, 21.5), (7.4, 21.5)]);
            p.fill(&[(11.8, 6.0), (17.0, 6.0), (16.6, 21.5), (13.2, 21.5)]);
        }
        Icon::Hand => {
            p.block((7.0, 11.0), (17.0, 20.5));
            for (x, y) in [(8.2, 5.5), (11.0, 3.8), (13.8, 4.4), (16.2, 6.4)] {
                Pen { width: 2.3, ..p }.line(&[(x, y), (x, 12.0)]);
            }
            Pen { width: 2.6, ..p }.line(&[(4.4, 11.5), (7.6, 15.5)]);
        }
        Icon::Cape => {
            p.fill(&[(8.5, 3.5), (15.5, 3.5), (20.0, 20.0), (12.0, 21.5), (4.0, 20.0)]);
        }
        Icon::Shoe => {
            p.fill(&[(4.0, 7.0), (10.5, 7.0), (12.0, 11.0), (12.0, 17.0), (4.0, 17.0)]);
            p.fill(&[(10.0, 10.0), (19.0, 13.0), (21.0, 15.5), (21.0, 17.0), (10.0, 17.0)]);
            p.line(&[(4.2, 19.6), (20.8, 19.6)]);
        }
        Icon::Face => {
            p.circle((12.0, 12.0), 8.8);
            p.dot((9.0, 10.5), 1.2);
            p.dot((15.0, 10.5), 1.2);
            p.line(&[(9.5, 15.5), (14.5, 15.5)]);
        }
        Icon::Hair => {
            p.arc((12.0, 12.5), 8.2, 0.0, 180.0);
            p.fill(&[(3.0, 12.8), (4.6, 7.0), (9.0, 3.6), (15.0, 3.6), (19.4, 7.0), (21.0, 12.8)]);
        }
        Icon::Beard => {
            p.arc((12.0, 11.0), 8.6, 180.0, 360.0);
            p.fill(&[(3.0, 11.0), (21.0, 11.0), (19.6, 16.6), (15.5, 20.8), (8.5, 20.8), (4.4, 16.6)]);
            Pen { color: theme::TEAL, width: 1.8, ..p }.line(&[(9.0, 15.0), (15.0, 15.0)]);
        }
        Icon::Lips => {
            p.fill(&[(2.0, 12.0), (8.5, 7.5), (12.0, 9.0), (12.0, 12.0)]);
            p.fill(&[(12.0, 12.0), (12.0, 9.0), (15.5, 7.5), (22.0, 12.0)]);
            p.fill(&[(3.5, 13.4), (20.5, 13.4), (15.5, 17.5), (8.5, 17.5)]);
        }
        Icon::Ear => {
            p.line(&[
                (7.0, 13.5), (5.8, 9.0), (7.2, 5.0), (11.0, 3.0), (15.4, 3.8), (18.2, 7.4), (17.6, 11.8),
                (14.6, 15.0), (13.6, 18.8), (11.0, 21.0), (8.4, 19.4),
            ]);
            p.line(&[(9.6, 10.0), (10.4, 7.4), (13.0, 7.0), (14.4, 9.2), (12.4, 12.0), (11.2, 14.4)]);
        }
        Icon::Mustache => {
            for side in [-1.0, 1.0] {
                let x = |v: f32| 12.0 + v * side;
                p.fill(&[(x(0.0), 9.2), (x(4.0), 8.6), (x(7.0), 12.2), (x(4.0), 15.6), (x(0.0), 13.2)]);
                p.fill(&[(x(6.0), 11.0), (x(10.4), 10.4), (x(8.0), 14.4), (x(3.6), 15.7)]);
            }
        }
        Icon::Brow => {
            p.fill(&[(2.5, 8.5), (10.5, 11.5), (10.0, 14.6), (3.4, 11.6)]);
            p.fill(&[(21.5, 8.5), (13.5, 11.5), (14.0, 14.6), (20.6, 11.6)]);
        }
        Icon::Nose => {
            p.fill(&[(11.0, 3.0), (13.0, 3.0), (18.5, 17.0), (5.5, 17.0)]);
            p.dot((7.4, 17.2), 2.6);
            p.dot((16.6, 17.2), 2.6);
            p.dot((12.0, 18.0), 2.8);
        }
        Icon::Glasses => {
            p.frame((2.5, 9.0), (10.2, 15.5));
            p.frame((13.8, 9.0), (21.5, 15.5));
            p.line(&[(10.2, 11.0), (13.8, 11.0)]);
        }
        Icon::Extras => {
            p.circle((12.0, 12.0), 8.8);
            for (x, y, r) in [(8.0, 9.5, 1.4), (14.8, 8.6, 1.0), (16.0, 13.4, 1.6), (10.6, 15.6, 1.1)] {
                p.dot((x, y), r);
            }
        }
    }
}

/// A small flat button. Greyed out and silent when not `enabled`.
pub fn button(ui: &mut egui::Ui, icon: Icon, enabled: bool, tip: &str) -> Response {
    sized_button(ui, icon, enabled, tip, 28.0)
}

pub fn sized_button(ui: &mut egui::Ui, icon: Icon, enabled: bool, tip: &str, side: f32) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
        // Icons have no text for tests to look for.
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(tip.to_string()), rect));
        let color = if !enabled {
            MUTED.gamma_multiply(0.45)
        } else if response.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgb(190, 203, 232)
        };
        if enabled && response.hovered() {
            ui.painter()
                .rect_filled(rect, 4.0, Color32::from_white_alpha(22));
        }
        paint(ui.painter(), icon, Rect::from_center_size(rect.center(), Vec2::splat(side * 0.62)), color);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));
        response.on_hover_text(tip)
    })
    .inner
}

/// A button that stays lit while `on`.
pub fn toggle(ui: &mut egui::Ui, icon: Icon, enabled: bool, on: bool, tip: &str) -> Response {
    let spot = ui.painter().add(egui::Shape::Noop);
    let response = button(ui, icon, enabled, tip);
    if on && enabled {
        let lit = egui::Shape::rect_filled(response.rect, 4.0, theme::TEAL);
        ui.painter().set(spot, lit);
    }
    response
}

/// The classic editor's round teal button.
pub fn round_button(ui: &mut egui::Ui, icon: Icon, enabled: bool, tip: &str) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
        let fill = match (enabled, response.hovered()) {
            (false, _) => theme::CARD,
            (_, true) => theme::TEAL_LIGHT,
            _ => theme::TEAL,
        };
        ui.painter().circle_filled(rect.center(), 18.0, fill);
        let color = if enabled { Color32::WHITE } else { MUTED };
        paint(ui.painter(), icon, Rect::from_center_size(rect.center(), Vec2::splat(19.0)), color);
        response.on_hover_text(tip)
    })
    .inner
}
