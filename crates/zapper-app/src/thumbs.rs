//! Asset thumbnails, loaded on background threads.
//!
//! The tray asks for a thumbnail every frame it is visible. The first request
//! queues the work and returns nothing; the picture appears once a worker has
//! finished, so browsing never stalls the editor.

use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use tiny_skia::Pixmap;
use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::{import_animated_clip, Mat};
use zapper_core::{Actor, Character, Project, Scene, SceneBackground, ThemeCatalog};
use zapper_render::{draw_ops, ops_bounds, Palette, StageRenderer, StageView};

use crate::theme::{BACKDROP, BACKDROP_HEX};

const WIDTH: u32 = 216;
const HEIGHT: u32 = 136;
/// Characters are taller than they are wide, and props are anything.
const PORTRAIT: (u32, u32) = (126, 156);
const SQUARE: (u32, u32) = (144, 144);
/// Enough for several trays; the cache is emptied when it grows past this.
const MAX_TEXTURES: usize = 1500;

pub enum Source {
    /// A picture file.
    Image(PathBuf),
    /// Vector art such as a prop or effect.
    Clip(PathBuf),
    Character(Box<Pose>, AssetStore, Arc<ThemeCatalog>),
    /// One part of a character's design, without the character.
    Part(Box<Character>, String, AssetStore, Arc<ThemeCatalog>),
    /// The opening frame of a project, lit and held still.
    Scene(Box<Project>, AssetStore, Arc<ThemeCatalog>),
    /// What a project looks like at some moment.
    Moment(Box<Project>, f32, AssetStore, Arc<ThemeCatalog>),
}

/// A character doing something.
#[derive(Default)]
pub struct Pose {
    pub character: Character,
    /// Action id; empty for standing.
    pub action: String,
    /// Expression id; empty for the action's own.
    pub facial: String,
    pub shot: Shot,
}

/// How much of a character a picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shot {
    /// Everything, as large as it fits.
    #[default]
    Whole,
    /// Only the head, for expression pictures.
    Face,
    /// On the same ground and in the same size for every action, facing the
    /// way it does in the scene. Somebody who kneels is smaller.
    Action { flip: bool },
}

/// A worker's renderer, kept while the theme stays the same so artwork shared
/// by many thumbnails is only read once.
type Renderer = Option<(Arc<ThemeCatalog>, StageRenderer)>;

fn renderer(
    slot: &mut Renderer,
    store: AssetStore,
    catalog: Arc<ThemeCatalog>,
) -> &mut StageRenderer {
    // An imported movie adds files of its own.
    let same = |c: &Arc<ThemeCatalog>, r: &StageRenderer| {
        Arc::ptr_eq(c, &catalog) && r.store().extra_roots() == store.extra_roots()
    };
    if !matches!(slot, Some((c, r)) if same(c, r)) {
        *slot = None;
    }
    let make = || (catalog.clone(), StageRenderer::new(store, catalog));
    &mut slot.get_or_insert_with(make).1
}

type Job = (String, Source);

pub struct Thumbnails {
    textures: HashMap<String, Option<TextureHandle>>,
    pending: HashSet<String>,
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<(String, Option<ColorImage>)>,
}

impl Thumbnails {
    pub fn new(ctx: &egui::Context) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (done_tx, done) = mpsc::channel();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get() / 2)
            .clamp(1, 4);
        for _ in 0..workers {
            let (job_rx, done_tx, ctx) = (job_rx.clone(), done_tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut kept: Renderer = None;
                loop {
                    let job = match job_rx.lock() {
                        Ok(rx) => rx.recv(),
                        Err(_) => return,
                    };
                    let Ok((key, source)) = job else { return };
                    // One unreadable asset must not take the worker down with it.
                    let drawn = catch_unwind(AssertUnwindSafe(|| render(source, &mut kept)));
                    let image = drawn.unwrap_or_else(|_| {
                        kept = None;
                        None
                    });
                    if done_tx.send((key, image)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self {
            textures: HashMap::new(),
            pending: HashSet::new(),
            jobs,
            done,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((key, image)) = self.done.try_recv() {
            // Results for a theme that was switched away from are dropped.
            if !self.pending.remove(&key) {
                continue;
            }
            let texture = image.map(|i| ctx.load_texture(&key, i, TextureOptions::LINEAR));
            self.textures.insert(key, texture);
        }
    }

    /// The thumbnail if it is ready. `source` is only called on first use.
    pub fn get(
        &mut self,
        key: &str,
        source: impl FnOnce() -> Option<Source>,
    ) -> Option<TextureHandle> {
        if let Some(t) = self.textures.get(key) {
            return t.clone();
        }
        if self.pending.contains(key) {
            return None;
        }
        if self.textures.len() > MAX_TEXTURES {
            self.textures.clear();
        }
        match source() {
            Some(source) => {
                self.pending.insert(key.to_string());
                let _ = self.jobs.send((key.to_string(), source));
            }
            None => {
                self.textures.insert(key.to_string(), None);
            }
        }
        None
    }

    /// Drop a picture that somebody else keeps now.
    pub fn forget(&mut self, key: &str) {
        self.textures.remove(key);
    }

    #[cfg(test)]
    pub fn loaded(&self) -> usize {
        self.textures.values().flatten().count()
    }

    pub fn clear(&mut self) {
        self.textures.clear();
        self.pending.clear();
    }
}

fn render(source: Source, kept: &mut Renderer) -> Option<ColorImage> {
    let pixmap = match source {
        Source::Image(path) => shrink(&zapper_render::draw::load_image(&path).ok()?)?,
        Source::Clip(path) => {
            let (width, height) = SQUARE;
            let clip = import_animated_clip("thumb", &std::fs::read(path).ok()?).ok()?;
            // Some effects start almost empty, so show their fullest frame.
            let (ops, bounds) = clip
                .frames
                .iter()
                .rev()
                .filter_map(|f| Some((&f.ops, ops_bounds(&f.ops, Mat::IDENTITY)?)))
                .max_by_key(|(ops, _)| ops.len())?;
            let (w, h) = (
                (bounds.2 - bounds.0).max(1.0),
                (bounds.3 - bounds.1).max(1.0),
            );
            let s = ((width as f32 - 16.0) / w).min((height as f32 - 16.0) / h);
            let mut pixmap = Pixmap::new(width, height)?;
            let [r, g, b, _] = BACKDROP.to_array();
            pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
            let m = Mat {
                a: s,
                b: 0.0,
                c: 0.0,
                d: s,
                tx: width as f32 * 0.5 - (bounds.0 + w * 0.5) * s,
                ty: height as f32 * 0.5 - (bounds.1 + h * 0.5) * s,
            };
            draw_ops(&mut pixmap, ops, &clip.images, m, 1.0, &Palette::default());
            pixmap
        }
        Source::Character(pose, store, catalog) => {
            let (width, height) = if pose.shot == Shot::Face { SQUARE } else { PORTRAIT };
            let mut actor = Actor::new(&pose.character, 0);
            (actor.x, actor.y) = (0.0, 0.0);
            if let Shot::Action { flip } = pose.shot {
                actor.flip = flip;
            }
            let mut standing = actor.clone();
            if let Some(shape) = catalog.bodyshape(&pose.character.bodyshape) {
                standing.cues[0].action_id = shape.default_action.clone();
            }
            if !pose.action.is_empty() {
                actor.cues[0].action_id = pose.action;
            }
            actor.cues[0].facial_id = Some(pose.facial).filter(|f| !f.is_empty());
            let mut project = Project {
                theme_id: catalog.id.clone(),
                width,
                height,
                cast: vec![pose.character],
                ..Default::default()
            };
            let scene = Scene::default();
            let renderer = renderer(kept, store, catalog);
            let b = renderer.object_bounds(
                &project,
                &scene,
                zapper_render::StageObject::Actor(&actor),
                0.0,
            )?;
            let (w, h) = ((b[2] - b[0]).max(1.0), (b[3] - b[1]).max(1.0));
            let mut s = ((width as f32 - 8.0) / w).min((height as f32 - 8.0) / h);
            let mut middle = (b[1] + b[3]) * 0.5;
            if let Shot::Action { .. } = pose.shot {
                let usual = renderer.object_bounds(
                    &project,
                    &scene,
                    zapper_render::StageObject::Actor(&standing),
                    0.0,
                );
                let tall = usual.map_or(h, |b| (b[3] - b[1]).max(1.0));
                s = s.min((height as f32 - 14.0) / tall);
                // Feet on the ground, but all of it in the picture.
                let floor = (height as f32 - 8.0).min(height as f32 - 4.0 - b[3] * s);
                let floor = floor.max(4.0 - b[1] * s);
                middle = (height as f32 * 0.5 - floor) / s;
            }
            if pose.shot == Shot::Face {
                // The head is roughly the top 45% of a classic character.
                s = (height as f32 - 8.0) / (h * 0.45);
                middle = b[1] + h * 0.225;
            }
            actor.scale *= s;
            actor.x = width as f32 * 0.5 - (b[0] + b[2]) * 0.5 * s;
            actor.y = height as f32 * 0.5 - middle * s;
            project.scenes = vec![Scene {
                actors: vec![actor],
                background: Some(SceneBackground {
                    color: Some(BACKDROP_HEX.into()),
                    ..Default::default()
                }),
                ..scene
            }];
            renderer.render_project(&project, 0.0, width, height)
        }
        Source::Part(character, category, store, catalog) => {
            renderer(kept, store, catalog).part_picture(&character, &category, WIDTH)?
        }
        Source::Scene(project, store, catalog) => {
            let view = StageView {
                editing: true,
                ..Default::default()
            };
            let scene = project.scenes.first()?;
            renderer(kept, store, catalog)
                .render_view(&project, scene, 0.0, WIDTH, shape(&project), view)
        }
        Source::Moment(project, t, store, catalog) => renderer(kept, store, catalog)
            .render_project(&project, t, WIDTH, shape(&project)),
    };
    Some(ColorImage {
        size: [pixmap.width() as usize, pixmap.height() as usize],
        pixels: pixmap
            .pixels()
            .iter()
            .map(|p| {
                egui::Color32::from_rgba_premultiplied(p.red(), p.green(), p.blue(), p.alpha())
            })
            .collect(),
    })
}

/// The height that gives a project its own shape, so there are no bars.
fn shape(project: &Project) -> u32 {
    (WIDTH * project.height / project.width.max(1)).max(1)
}

/// Average blocks of pixels so a thumbnail does not keep a full-size picture in
/// video memory.
fn shrink(src: &Pixmap) -> Option<Pixmap> {
    let step = (src.width() / WIDTH).min(src.height() / HEIGHT).max(1);
    if step == 1 {
        return Some(src.clone());
    }
    let (w, h) = (src.width() / step, src.height() / step);
    let mut out = Pixmap::new(w, h)?;
    let stride = src.width() as usize * 4;
    let n = step * step;
    for (i, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % w * step, i as u32 / w * step);
        let mut sum = [0u32; 4];
        for dy in 0..step {
            let row = (y + dy) as usize * stride + x as usize * 4;
            for p in src.data()[row..row + step as usize * 4].chunks_exact(4) {
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += *v as u32;
                }
            }
        }
        for (p, s) in px.iter_mut().zip(sum) {
            *p = (s / n) as u8;
        }
    }
    Some(out)
}
