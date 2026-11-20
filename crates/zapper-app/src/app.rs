//! The Zapper desktop editor shell.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::Instant;

use eframe::egui::{
    self, Align, Color32, Layout, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions,
    Vec2,
};
use zapper_assets::catalog::{default_character, CatalogCache};
use zapper_assets::store::AssetStore;
use zapper_core::{
    format_time, new_id, Actor, AssetEntry, Bubble, BubbleKind, Character, CharacterKind,
    EffectObject, Project, PropObject, Scene, SceneBackground, SoundClip, SpeechCue, ThemeCatalog,
};
use zapper_export::{export_project, ExportOptions};
use zapper_render::StageRenderer;

use crate::creator::CreatorState;
use crate::theme::{self, ACCENT, BG, CYAN, DANGER, MUTED, TEXT};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    None,
    Actor(String),
    Prop(String),
    Bubble(String),
    Effect(String),
}

impl Selection {
    pub(crate) fn is_actor(&self) -> Option<&str> {
        match self {
            Selection::Actor(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayTab {
    Characters,
    Backgrounds,
    Props,
    Sounds,
    Effects,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Maker,
    Creator,
}

struct ExportUi {
    open: bool,
    running: bool,
    progress: f32,
    path: String,
    width: u32,
    height: u32,
    fps: u32,
    preset: String,
    crf: u32,
    include_audio: bool,
    rx: Option<mpsc::Receiver<ExportMessage>>,
    result: Option<Result<String, String>>,
}

enum ExportMessage {
    Progress(f32),
    Done(Result<String, String>),
}

/// The desktop application.
pub struct ZapperApp {
    pub(crate) store: AssetStore,
    pub(crate) catalogs: CatalogCache,
    pub(crate) catalog: Arc<ThemeCatalog>,
    pub(crate) renderer: StageRenderer,
    pub(crate) project: Project,
    pub(crate) scene_index: usize,
    pub(crate) time: f32,
    pub(crate) playing: bool,
    pub(crate) selected: Selection,
    pub(crate) timeline_zoom: f32,
    pub(crate) tray: TrayTab,
    pub(crate) search: String,
    pub(crate) mode: Mode,
    pub(crate) creator: CreatorState,

    stage_texture: Option<TextureHandle>,
    pub(crate) stage_dirty: bool,
    rendered_time: f32,
    thumbnails: HashMap<String, Option<TextureHandle>>,

    status: String,
    status_at: Instant,
    startup_error: Option<String>,

    show_open: bool,
    show_export: bool,
    show_settings: bool,
    show_help: bool,
    confirm_new: bool,
    export_ui: ExportUi,

    blink: f32,
}

impl ZapperApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::configure(&cc.egui_ctx);
        let wanted = std::env::var("ZAPPER_THEME").ok();
        let (store, startup_error) = match AssetStore::require_default() {
            Ok(s) => (s, None),
            Err(e) => (dummy_store(), Some(e.to_string())),
        };
        let mut catalogs = CatalogCache::new(store.clone());
        let theme_id = wanted
            .filter(|t| catalogs.summary(t).is_some())
            .or_else(|| {
                catalogs
                    .summary("custom")
                    .map(|_| "custom".to_string())
            })
            .or_else(|| catalogs.summaries().first().map(|s| s.id.clone()))
            .unwrap_or_else(|| "custom".into());
        let catalog = catalogs
            .get(&theme_id)
            .unwrap_or_else(|_| Arc::new(ThemeCatalog {
                id: "custom".into(),
                name: "Comedy World".into(),
                ..Default::default()
            }));
        let project = new_project(&catalog);
        let renderer = StageRenderer::new(store.clone(), catalog.clone());
        let creator = CreatorState::new(&catalog, &store);
        let start_creator = std::env::var("ZAPPER_START")
            .map(|v| v.eq_ignore_ascii_case("creator"))
            .unwrap_or(false);

        Self {
            store,
            catalogs,
            catalog,
            renderer,
            project,
            scene_index: 0,
            time: 0.0,
            playing: false,
            selected: Selection::None,
            timeline_zoom: 78.0,
            tray: TrayTab::Characters,
            search: String::new(),
            mode: if start_creator { Mode::Creator } else { Mode::Maker },
            creator,
            stage_texture: None,
            stage_dirty: true,
            rendered_time: -1.0,
            thumbnails: HashMap::new(),
            status: "Welcome to Zapper. Everything runs offline — no Flash required.".into(),
            status_at: Instant::now(),
            startup_error,
            show_open: false,
            show_export: false,
            show_settings: false,
            show_help: false,
            confirm_new: false,
            export_ui: ExportUi {
                open: false,
                running: false,
                progress: 0.0,
                path: default_export_path(),
                width: 1100,
                height: 720,
                fps: 24,
                preset: "medium".into(),
                crf: 20,
                include_audio: true,
                rx: None,
                result: None,
            },
            blink: 0.0,
        }
    }

    pub(crate) fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_at = Instant::now();
    }

    pub(crate) fn scene(&self) -> &Scene {
        &self.project.scenes[self.scene_index.min(self.project.scenes.len() - 1)]
    }

    pub(crate) fn scene_mut(&mut self) -> &mut Scene {
        let i = self.scene_index.min(self.project.scenes.len() - 1);
        &mut self.project.scenes[i]
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.stage_dirty = true;
    }

    fn duration(&self) -> f32 {
        self.project.duration().max(0.1)
    }

    fn new_project_here(&mut self) {
        self.project = new_project(&self.catalog);
        self.scene_index = 0;
        self.time = 0.0;
        self.playing = false;
        self.selected = Selection::None;
        self.renderer.clear_caches();
        self.stage_dirty = true;
        self.set_status("New video created.");
    }

    fn load_theme(&mut self, theme_id: &str) {
        let Ok(catalog) = self.catalogs.get(theme_id) else {
            self.set_status(format!("Could not load theme '{theme_id}'."));
            return;
        };
        self.catalog = catalog.clone();
        self.renderer = StageRenderer::new(self.store.clone(), catalog.clone());
        self.project = new_project(&catalog);
        self.scene_index = 0;
        self.time = 0.0;
        self.playing = false;
        self.selected = Selection::None;
        self.creator = CreatorState::new(&catalog, &self.store);
        self.thumbnails.clear();
        self.stage_texture = None;
        self.stage_dirty = true;
        self.set_status(format!("Loaded {} theme.", catalog.name));
    }

    fn set_background(&mut self, entry: &AssetEntry) {
        let bg = SceneBackground {
            asset_id: entry.id.clone(),
            name: entry.name.clone(),
            file: Some(entry.file.clone()),
            color: Some("#DCE6F0".into()),
            composite: entry.composite.clone(),
            colors: Default::default(),
        };
        self.scene_mut().background = Some(bg);
        self.stage_dirty = true;
        self.set_status(format!("Background: {}", entry.name));
    }

    pub(crate) fn add_character(&mut self, character: Character) {
        let layer = self.scene().next_layer();
        self.project.ensure_cast(character.clone());
        let mut actor = Actor::new(&character, layer);
        actor.x = 275.0;
        actor.y = 325.0;
        let id = actor.id.clone();
        self.scene_mut().actors.push(actor);
        self.selected = Selection::Actor(id);
        self.stage_dirty = true;
        self.set_status(format!("Added {}", character.name));
    }

    fn add_prop(&mut self, entry: &AssetEntry) {
        let layer = self.scene().next_layer();
        let mut prop = PropObject::new(entry.id.clone(), entry.name.clone(), layer);
        prop.x = 275.0;
        prop.y = 300.0;
        self.scene_mut().props.push(prop);
        self.stage_dirty = true;
        self.set_status(format!("Added prop: {}", entry.name));
    }

    fn add_effect(&mut self, entry: &AssetEntry) {
        let layer = self.scene().next_layer() + 50;
        let effect = EffectObject {
            id: new_id("effect"),
            asset_id: entry.id.clone(),
            name: entry.name.clone(),
            x: 275.0,
            y: 180.0,
            scale: 1.0,
            rotation: 0.0,
            opacity: 1.0,
            layer,
            start: self.time,
            duration: 2.0,
            hidden: false,
        };
        self.scene_mut().effects.push(effect);
        self.stage_dirty = true;
        self.set_status(format!("Added effect: {}", entry.name));
    }

    fn add_sound(&mut self, entry: &AssetEntry) {
        let secs = entry
            .duration_ms
            .map(|d| d as f32 / 1000.0)
            .filter(|d| *d > 0.1)
            .unwrap_or(3.0);
        let mut sound = SoundClip::new(entry.id.clone(), entry.name.clone(), secs);
        sound.start = self.time;
        self.scene_mut().sounds.push(sound);
        self.set_status(format!("Added sound: {}", entry.name));
    }

    fn add_bubble(&mut self, kind: BubbleKind) {
        let mut bubble = Bubble::default();
        bubble.kind = kind;
        bubble.start = self.time;
        bubble.duration = 3.0;
        if kind == BubbleKind::Caption {
            bubble.x = 40.0;
            bubble.y = 292.0;
            bubble.w = 470.0;
            bubble.h = 52.0;
            bubble.font_size = 17.0;
        }
        if let Selection::Actor(id) = &self.selected {
            if let Some(actor) = self.scene().actor(id) {
                bubble.x = (actor.x - bubble.w * 0.5).clamp(4.0, 550.0 - bubble.w - 4.0);
                bubble.y = (actor.y - 150.0 * actor.scale - bubble.h).clamp(4.0, 300.0);
            }
        }
        let id = bubble.id.clone();
        self.scene_mut().bubbles.push(bubble);
        self.selected = Selection::Bubble(id);
        self.stage_dirty = true;
        self.set_status(format!("Added {}", bubble_kind_name(kind)));
    }

    fn delete_selected(&mut self) {
        let sel = self.selected.clone();
        let scene = self.scene_mut();
        match sel {
            Selection::Actor(id) => scene.actors.retain(|a| a.id != id),
            Selection::Prop(id) => scene.props.retain(|p| p.id != id),
            Selection::Bubble(id) => scene.bubbles.retain(|b| b.id != id),
            Selection::Effect(id) => scene.effects.retain(|e| e.id != id),
            Selection::None => {}
        }
        self.selected = Selection::None;
        self.stage_dirty = true;
    }

    fn hit_test(&self, x: f32, y: f32) -> Selection {
        let scene = self.scene();
        let mut best: (i32, Selection) = (i32::MIN, Selection::None);
        for b in &scene.bubbles {
            if !b.visible_at(self.time) {
                continue;
            }
            if x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h {
                if b.layer >= best.0 {
                    best = (b.layer, Selection::Bubble(b.id.clone()));
                }
            }
        }
        for a in &scene.actors {
            if !a.visible_at(self.time, scene.duration) {
                continue;
            }
            let half = 66.0 * a.scale.max(0.3);
            if x >= a.x - half && x <= a.x + half && y >= a.y - 138.0 * a.scale && y <= a.y + 6.0 {
                if a.layer >= best.0 {
                    best = (a.layer, Selection::Actor(a.id.clone()));
                }
            }
        }
        for p in &scene.props {
            if !p.visible_at(self.time, scene.duration) {
                continue;
            }
            let half = 70.0 * p.scale_x.abs().max(0.3);
            if x >= p.x - half && x <= p.x + half && y >= p.y - half && y <= p.y + half {
                if p.layer >= best.0 {
                    best = (p.layer, Selection::Prop(p.id.clone()));
                }
            }
        }
        for e in &scene.effects {
            if !e.visible_at(self.time) {
                continue;
            }
            let half = 70.0 * e.scale.abs().max(0.3);
            if x >= e.x - half && x <= e.x + half && y >= e.y - half && y <= e.y + half {
                if e.layer >= best.0 {
                    best = (e.layer, Selection::Effect(e.id.clone()));
                }
            }
        }
        best.1
    }

    fn selection_rect(&self) -> Option<Rect> {
        let scene = self.scene();
        let (x0, y0, x1, y1) = match &self.selected {
            Selection::Actor(id) => {
                let a = scene.actor(id)?;
                (
                    a.x - 62.0 * a.scale,
                    a.y - 135.0 * a.scale,
                    a.x + 62.0 * a.scale,
                    a.y + 4.0,
                )
            }
            Selection::Prop(id) => {
                let p = scene.props.iter().find(|p| &p.id == id)?;
                (
                    p.x - 62.0 * p.scale_x.abs(),
                    p.y - 62.0 * p.scale_y.abs(),
                    p.x + 62.0 * p.scale_x.abs(),
                    p.y + 62.0 * p.scale_y.abs(),
                )
            }
            Selection::Bubble(id) => {
                let b = scene.bubbles.iter().find(|b| &b.id == id)?;
                (b.x, b.y, b.x + b.w, b.y + b.h)
            }
            Selection::Effect(id) => {
                let e = scene.effects.iter().find(|e| &e.id == id)?;
                (e.x - 55.0, e.y - 55.0, e.x + 55.0, e.y + 55.0)
            }
            Selection::None => return None,
        };
        Some(Rect::from_min_max(
            egui::pos2(x0, y0),
            egui::pos2(x1, y1),
        ))
    }

    fn apply_drag(&mut self, delta: Vec2, image_w: f32) {
        let dx = delta.x * 550.0 / image_w.max(1.0);
        let dy = delta.y * 360.0 / image_w.max(1.0);
        let sel = self.selected.clone();
        match sel {
            Selection::Actor(id) => {
                if let Some(a) = self.scene_mut().actor_mut(&id) {
                    a.x += dx;
                    a.y += dy;
                }
            }
            Selection::Prop(id) => {
                if let Some(p) = self.scene_mut().props.iter_mut().find(|p| p.id == id) {
                    p.x += dx;
                    p.y += dy;
                }
            }
            Selection::Bubble(id) => {
                if let Some(b) = self.scene_mut().bubbles.iter_mut().find(|b| b.id == id) {
                    b.x += dx;
                    b.y += dy;
                }
            }
            Selection::Effect(id) => {
                if let Some(e) = self.scene_mut().effects.iter_mut().find(|e| e.id == id) {
                    e.x += dx;
                    e.y += dy;
                }
            }
            Selection::None => {}
        }
        self.stage_dirty = true;
    }

    // -- Playback / render -------------------------------------------------

    fn advance(&mut self, ctx: &egui::Context) {
        if self.playing {
            let dt = ctx.input(|i| i.stable_dt).min(0.1);
            self.time += dt;
            let total = self.duration();
            if self.time >= total {
                self.time = 0.0;
            }
            ctx.request_repaint();
        }
        self.blink += ctx.input(|i| i.stable_dt);
        let changed = (self.time - self.rendered_time).abs() > 0.0005;
        if self.stage_dirty || changed || self.playing {
            self.sync_stage(ctx);
            self.stage_dirty = false;
            self.rendered_time = self.time;
        }
    }

    fn sync_stage(&mut self, ctx: &egui::Context) {
        let pixmap = self.renderer.render_project(&self.project, self.time, 825, 540);
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [pixmap.width() as usize, pixmap.height() as usize],
            pixmap.data(),
        );
        self.stage_texture =
            Some(ctx.load_texture("zapper_stage", image, TextureOptions::LINEAR));
    }

    pub(crate) fn preview_audio(&mut self) {
        let project = self.project.clone();
        let store = self.store.clone();
        let catalog = self.catalog.clone();
        self.set_status("Mixing audio preview…");
        std::thread::spawn(move || {
            let mut mixer = zapper_audio::AudioMixer::new();
            match mixer.mix_project(&project, &store, &catalog) {
                Ok(pcm) => {
                    let _ = zapper_audio::preview(&mut mixer, &pcm);
                }
                Err(e) => eprintln!("audio preview failed: {e}"),
            }
        });
    }

    // -- Persistence -------------------------------------------------------

    fn save_project(&mut self) {
        let dir = projects_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.set_status(format!("Could not create {}: {e}", dir.display()));
            return;
        }
        let name = slug(&self.project.title);
        let path = dir.join(format!("{name}.zapper.json"));
        self.project.modified_at = zapper_core::now_string();
        match serde_json::to_string_pretty(&self.project)
            .map_err(anyhow::Error::from)
            .and_then(|json| std::fs::write(&path, json).map_err(anyhow::Error::from))
        {
            Ok(()) => self.set_status(format!("Saved {}", path.display())),
            Err(e) => self.set_status(format!("Save failed: {e}")),
        }
    }

    fn load_project(&mut self, path: &std::path::Path) {
        let result = std::fs::read_to_string(path)
            .map_err(anyhow::Error::from)
            .and_then(|s| serde_json::from_str::<Project>(&s).map_err(anyhow::Error::from));
        match result {
            Ok(mut project) => {
                if project.scenes.is_empty() {
                    project.scenes.push(Scene::default());
                }
                if project.theme_id != self.catalog.id {
                    if let Ok(catalog) = self.catalogs.get(&project.theme_id) {
                        self.catalog = catalog.clone();
                        self.renderer =
                            StageRenderer::new(self.store.clone(), catalog.clone());
                        self.creator = CreatorState::new(&catalog, &self.store);
                        self.thumbnails.clear();
                    }
                }
                self.project = project;
                self.scene_index = 0;
                self.time = 0.0;
                self.playing = false;
                self.selected = Selection::None;
                self.renderer.clear_caches();
                self.stage_dirty = true;
                self.set_status(format!("Opened {}", path.display()));
                self.show_open = false;
            }
            Err(e) => self.set_status(format!("Open failed: {e}")),
        }
    }

    // -- Export ------------------------------------------------------------

    fn start_export(&mut self) {
        if self.export_ui.running {
            return;
        }
        let path = PathBuf::from(self.export_ui.path.trim());
        let path = if path.extension().is_none() {
            path.with_extension("mp4")
        } else {
            path
        };
        let options = ExportOptions {
            width: self.export_ui.width.max(64),
            height: self.export_ui.height.max(64),
            fps: self.export_ui.fps.max(1),
            crf: self.export_ui.crf,
            preset: self.export_ui.preset.clone(),
            include_audio: self.export_ui.include_audio,
        };
        let project = self.project.clone();
        let store = self.store.clone();
        let catalog = self.catalog.clone();
        let (tx, rx) = mpsc::channel();
        self.export_ui.running = true;
        self.export_ui.progress = 0.0;
        self.export_ui.result = None;
        self.export_ui.rx = Some(rx);
        std::thread::spawn(move || {
            let mut renderer = StageRenderer::new(store, catalog);
            let mut send = |p: f32| {
                let _ = tx.send(ExportMessage::Progress(p));
            };
            let result = export_project(&project, &mut renderer, &path, &options, &mut send)
                .map(|_| path.display().to_string())
                .map_err(|e| e.to_string());
            let _ = tx.send(ExportMessage::Done(result));
        });
    }

    fn poll_export(&mut self, ctx: &egui::Context) {
        let mut messages = Vec::new();
        if let Some(rx) = &self.export_ui.rx {
            while let Ok(m) = rx.try_recv() {
                messages.push(m);
            }
            if !messages.is_empty() {
                ctx.request_repaint();
            }
        }
        for m in messages {
            match m {
                ExportMessage::Progress(p) => self.export_ui.progress = p,
                ExportMessage::Done(result) => {
                    self.export_ui.running = false;
                    self.export_ui.rx = None;
                    self.export_ui.progress = 1.0;
                    match &result {
                        Ok(path) => self.set_status(format!("Exported {path}")),
                        Err(e) => self.set_status(format!("Export failed: {e}")),
                    }
                    self.export_ui.result = Some(result);
                }
            }
        }
    }

    // -- UI: top bar -------------------------------------------------------

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("zapper_top")
            .frame(
                egui::Frame::default()
                    .fill(Color32::from_rgb(20, 24, 32))
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ZAPPER")
                            .size(21.0)
                            .strong()
                            .color(ACCENT),
                    );
                    ui.add_space(6.0);
                    if ui
                        .selectable_label(self.mode == Mode::Maker, "Video Maker")
                        .clicked()
                    {
                        self.mode = Mode::Maker;
                    }
                    if ui
                        .selectable_label(self.mode == Mode::Creator, "Character Creator")
                        .clicked()
                    {
                        self.mode = Mode::Creator;
                        self.creator.sync(&self.catalog);
                    }
                    ui.separator();
                    if self.mode == Mode::Maker {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.project.title)
                                .desired_width(210.0)
                                .hint_text("Video title"),
                        );
                    } else {
                        ui.label(RichText::new("Character Creator").color(MUTED));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(theme::accent_button("Export")).clicked() {
                            self.show_export = true;
                        }
                        if ui.button("Save").clicked() {
                            self.save_project();
                        }
                        if ui.button("Open").clicked() {
                            self.show_open = true;
                        }
                        if ui.button("New").clicked() {
                            self.confirm_new = true;
                        }
                        ui.separator();
                        let summaries: Vec<(String, String)> = self
                            .catalogs
                            .summaries()
                            .iter()
                            .map(|s| (s.id.clone(), s.name.clone()))
                            .collect();
                        let current = self.catalog.name.clone();
                        egui::ComboBox::from_id_salt("theme_picker")
                            .selected_text(current)
                            .width(170.0)
                            .show_ui(ui, |ui| {
                                for (id, name) in &summaries {
                                    let selected = *id == self.catalog.id;
                                    if ui.selectable_label(selected, name).clicked() && !selected {
                                        let id = id.clone();
                                        self.load_theme(&id);
                                    }
                                }
                            });
                        if ui.button("?").on_hover_text("Help & shortcuts").clicked() {
                            self.show_help = true;
                        }
                    });
                });
            });
    }

    // -- UI: asset tray ----------------------------------------------------

    fn asset_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("asset_tray")
            .resizable(true)
            .default_width(272.0)
            .width_range(230.0..=380.0)
            .frame(theme::panel_frame())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("ASSETS").size(12.0).color(MUTED).strong());
                    if self.mode == Mode::Maker {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("+ Scene").clicked() {
                                let n = self.project.scenes.len() + 1;
                                self.project.scenes.push(Scene {
                                    name: format!("Scene {n}"),
                                    ..Default::default()
                                });
                                self.scene_index = self.project.scenes.len() - 1;
                                self.time = 0.0;
                                self.stage_dirty = true;
                            }
                        });
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search assets…")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let tabs = [
                        (TrayTab::Characters, "Characters"),
                        (TrayTab::Backgrounds, "Backgrounds"),
                        (TrayTab::Props, "Props"),
                        (TrayTab::Sounds, "Sounds"),
                        (TrayTab::Effects, "Effects"),
                        (TrayTab::Text, "Text"),
                    ];
                    for (tab, label) in tabs {
                        if ui.selectable_label(self.tray == tab, label).clicked() {
                            self.tray = tab;
                        }
                    }
                });
                ui.separator();
                let query = self.search.to_lowercase();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tray {
                        TrayTab::Characters => self.characters_tray(ui, &query),
                        TrayTab::Backgrounds => self.backgrounds_tray(ui, ctx, &query),
                        TrayTab::Props => self.props_tray(ui, &query),
                        TrayTab::Sounds => self.sounds_tray(ui, &query),
                        TrayTab::Effects => self.effects_tray(ui, &query),
                        TrayTab::Text => self.text_tray(ui),
                    });
            });
    }

    fn characters_tray(&mut self, ui: &mut egui::Ui, query: &str) {
        theme::section(ui, "Character Creator");
        let bodyshapes: Vec<(String, String, String)> = self
            .catalog
            .bodyshapes
            .iter()
            .filter(|b| query.is_empty() || b.name.to_lowercase().contains(query))
            .map(|b| (b.id.clone(), b.name.clone(), b.tag.clone()))
            .collect();
        for (id, name, tag) in bodyshapes {
            let label = if tag.is_empty() {
                name.clone()
            } else {
                format!("{name}  ·  {tag}")
            };
            if ui
                .add_sized([ui.available_width(), 30.0], egui::Button::new(label))
                .clicked()
            {
                if let Some(bs) = self.catalog.bodyshape(&id) {
                    let n = self.project.cast.len() + 1;
                    let ch = Character::from_bodyshape(
                        &self.catalog,
                        bs,
                        new_id("char"),
                        format!("{} {n}", bs.name),
                    );
                    self.add_character(ch);
                }
            }
        }

        if !self.catalog.prebuilt.is_empty() {
            theme::section(ui, "Prebuilt Characters");
            let chars: Vec<(String, String, usize)> = self
                .catalog
                .prebuilt
                .iter()
                .filter(|p| query.is_empty() || p.name.to_lowercase().contains(query))
                .map(|p| (p.id.clone(), p.name.clone(), p.actions.len()))
                .collect();
            for (id, name, actions) in chars {
                if ui
                    .add_sized(
                        [ui.available_width(), 30.0],
                        egui::Button::new(format!("{name}   ({actions} actions)")),
                    )
                    .clicked()
                {
                    if let Some(p) = self.catalog.prebuilt(&id) {
                        let ch = Character::from_prebuilt(
                            &self.catalog,
                            p,
                            new_id("char"),
                            p.name.clone(),
                        );
                        self.add_character(ch);
                    }
                }
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Open Character Creator").clicked() {
                self.mode = Mode::Creator;
                self.creator.sync(&self.catalog);
            }
        });
    }

    fn background_entry(&self, entry: &AssetEntry) -> (String, Option<PathBuf>) {
        let thumb = entry
            .thumb
            .as_ref()
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| self.store.background_preview(&self.catalog.id, &entry.id));
        (entry.id.clone(), thumb)
    }

    fn thumbnail(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        path: Option<PathBuf>,
    ) -> Option<TextureHandle> {
        if let Some(t) = self.thumbnails.get(key) {
            return t.clone();
        }
        let texture = path.and_then(|p| {
            let img = zapper_render::draw::load_image(&p).ok()?;
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [img.width() as usize, img.height() as usize],
                img.data(),
            );
            Some(ctx.load_texture(key.to_string(), image, TextureOptions::LINEAR))
        });
        self.thumbnails.insert(key.to_string(), texture.clone());
        texture
    }

    fn backgrounds_tray(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, query: &str) {
        let entries: Vec<AssetEntry> = self
            .catalog
            .composites
            .iter()
            .chain(self.catalog.backgrounds.iter())
            .filter(|b| query.is_empty() || b.name.to_lowercase().contains(query))
            .cloned()
            .collect();
        ui.horizontal_wrapped(|ui| {
            for entry in &entries {
                let (key, thumb_path) = self.background_entry(entry);
                let tex = self.thumbnail(ctx, &format!("bg:{key}"), thumb_path);
                ui.allocate_ui(Vec2::new(116.0, 96.0), |ui| {
                    ui.vertical(|ui| {
                        let clicked = if let Some(tex) = &tex {
                            ui.add(
                                egui::ImageButton::new((
                                    tex.id(),
                                    Vec2::new(108.0, 68.0),
                                ))
                                .corner_radius(6),
                            )
                            .clicked()
                        } else {
                            ui.add_sized([108.0, 68.0], egui::Button::new("—")).clicked()
                        };
                        ui.label(
                            RichText::new(truncate(&entry.name, 20))
                                .size(11.5)
                                .color(if clicked { ACCENT } else { TEXT }),
                        );
                        if clicked {
                            self.set_background(entry);
                        }
                    });
                });
            }
        });
        if entries.is_empty() {
            theme::muted(ui, "No backgrounds match that search.");
        }
    }

    fn props_tray(&mut self, ui: &mut egui::Ui, query: &str) {
        let entries: Vec<AssetEntry> = self
            .catalog
            .props
            .iter()
            .filter(|p| query.is_empty() || p.name.to_lowercase().contains(query))
            .take(400)
            .cloned()
            .collect();
        if query.is_empty() {
            theme::muted(ui, "Search to narrow 1,000+ props.");
        }
        ui.horizontal_wrapped(|ui| {
            for entry in &entries {
                if ui.button(truncate(&entry.name, 22)).clicked() {
                    self.add_prop(entry);
                }
            }
        });
    }

    fn sounds_tray(&mut self, ui: &mut egui::Ui, query: &str) {
        let entries: Vec<AssetEntry> = self
            .catalog
            .sounds
            .iter()
            .filter(|s| query.is_empty() || s.name.to_lowercase().contains(query))
            .take(400)
            .cloned()
            .collect();
        if query.is_empty() {
            theme::muted(ui, "Music and sound effects. Search to narrow the list.");
        }
        for entry in &entries {
            let dur = entry
                .duration_ms
                .map(|d| format!("{:.0}s", d as f32 / 1000.0))
                .unwrap_or_default();
            if ui
                .add_sized(
                    [ui.available_width(), 28.0],
                    egui::Button::new(format!("{}   {dur}", truncate(&entry.name, 30))),
                )
                .clicked()
            {
                self.add_sound(entry);
            }
        }
    }

    fn effects_tray(&mut self, ui: &mut egui::Ui, query: &str) {
        let entries: Vec<AssetEntry> = self
            .catalog
            .effects
            .iter()
            .filter(|e| query.is_empty() || e.name.to_lowercase().contains(query))
            .take(400)
            .cloned()
            .collect();
        ui.horizontal_wrapped(|ui| {
            for entry in &entries {
                if ui.button(truncate(&entry.name, 20)).clicked() {
                    self.add_effect(entry);
                }
            }
        });
        if entries.is_empty() {
            theme::muted(ui, "No effects match.");
        }
    }

    fn text_tray(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Add a bubble");
        for (kind, label, hint) in [
            (BubbleKind::Speech, "Speech", "Classic rounded speech bubble"),
            (BubbleKind::Thought, "Thought", "Cloud bubble with dotted tail"),
            (BubbleKind::Shout, "Shout", "Jagged excited bubble"),
            (BubbleKind::Caption, "Caption", "Wide subtitle bar"),
            (BubbleKind::Sign, "Sign", "Board on a post"),
            (BubbleKind::Blank, "Blank", "Empty shape"),
        ] {
            if ui
                .add_sized(
                    [ui.available_width(), 30.0],
                    egui::Button::new(format!("{label}")),
                )
                .on_hover_text(hint)
                .clicked()
            {
                self.add_bubble(kind);
            }
        }
        ui.add_space(8.0);
        theme::muted(
            ui,
            "Bubbles appear at the playhead. Edit text and timing in the Inspector.",
        );
    }

    // -- UI: inspector -----------------------------------------------------

    fn inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("inspector")
            .resizable(true)
            .default_width(286.0)
            .width_range(240.0..=400.0)
            .frame(theme::panel_frame())
            .show(ctx, |ui| {
                ui.label(RichText::new("INSPECTOR").size(12.0).color(MUTED).strong());
                ui.separator();
                match self.selected.clone() {
                    Selection::Actor(id) => self.actor_inspector(ui, &id),
                    Selection::Prop(id) => self.prop_inspector(ui, &id),
                    Selection::Bubble(id) => self.bubble_inspector(ui, &id),
                    Selection::Effect(id) => self.effect_inspector(ui, &id),
                    Selection::None => self.scene_inspector(ui),
                }
            });
    }

    fn scene_inspector(&mut self, ui: &mut egui::Ui) {
        let catalog = self.catalog.clone();
        theme::section(ui, "Scene");
        ui.horizontal(|ui| {
            ui.label("Name");
            if let Some(scene) = self.project.scenes.get_mut(self.scene_index) {
                ui.add(egui::TextEdit::singleline(&mut scene.name).desired_width(150.0));
            }
        });
        let mut duration = self.scene().duration;
        if ui
            .add(egui::Slider::new(&mut duration, 1.0..=120.0).text("Duration (s)"))
            .changed()
        {
            self.scene_mut().duration = duration;
            self.mark_dirty();
        }
        let bg_name = self
            .scene()
            .background
            .as_ref()
            .map(|b| b.name.clone())
            .unwrap_or_else(|| "None".into());
        ui.label(format!("Background: {bg_name}"));
        theme::muted(ui, "Choose a background from the Assets tray.");
        ui.add_space(8.0);
        theme::section(ui, "Camera");
        let mut cam = self.scene().camera.clone();
        let mut changed = false;
        egui::Grid::new("camera_grid")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Pan X");
                changed |= ui.add(egui::DragValue::new(&mut cam.x).speed(1.0)).changed();
                ui.end_row();
                ui.label("Pan Y");
                changed |= ui.add(egui::DragValue::new(&mut cam.y).speed(1.0)).changed();
                ui.end_row();
                ui.label("Zoom");
                changed |= ui
                    .add(egui::Slider::new(&mut cam.zoom, 0.3..=3.0))
                    .changed();
                ui.end_row();
                ui.label("Rotation");
                changed |= ui
                    .add(egui::Slider::new(&mut cam.rotation, -45.0..=45.0))
                    .changed();
                ui.end_row();
            });
        if changed {
            self.scene_mut().camera = cam;
            self.mark_dirty();
        }
        ui.add_space(8.0);
        theme::section(ui, "Theme");
        ui.label(&catalog.name);
        theme::muted(
            ui,
            format!(
                "{} backgrounds · {} props · {} sounds · {} effects",
                catalog.backgrounds.len() + catalog.composites.len(),
                catalog.props.len(),
                catalog.sounds.len(),
                catalog.effects.len()
            ),
        );
        ui.add_space(12.0);
        if ui.button("Play audio preview").clicked() {
            self.preview_audio();
        }
    }

    fn actor_inspector(&mut self, ui: &mut egui::Ui, id: &str) {
        let catalog = self.catalog.clone();
        let Some(index) = self.scene().actors.iter().position(|a| a.id == id) else {
            self.selected = Selection::None;
            return;
        };
        let character = self
            .project
            .character(&self.scene().actors[index].character_id)
            .cloned();
        let actor_name = self.scene().actors[index].name.clone();
        ui.label(RichText::new(&actor_name).size(16.0).strong());
        if let Some(ch) = &character {
            theme::muted(ui, format!("{} · {}", ch.name, if ch.kind == CharacterKind::Modular { "modular" } else { "prebuilt" }));
        }
        theme::section(ui, "Transform");
        let mut changed = false;
        {
            let actor = &mut self.scene_mut().actors[index];
            egui::Grid::new("actor_transform")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("X");
                    changed |= ui.add(egui::DragValue::new(&mut actor.x).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Y");
                    changed |= ui.add(egui::DragValue::new(&mut actor.y).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Scale");
                    changed |= ui
                        .add(egui::Slider::new(&mut actor.scale, 0.3..=2.2))
                        .changed();
                    ui.end_row();
                    ui.label("Rotation");
                    changed |= ui
                        .add(egui::Slider::new(&mut actor.rotation, -180.0..=180.0))
                        .changed();
                    ui.end_row();
                    ui.label("Opacity");
                    changed |= ui
                        .add(egui::Slider::new(&mut actor.opacity, 0.0..=1.0))
                        .changed();
                    ui.end_row();
                    ui.label("Layer");
                    changed |= ui.add(egui::DragValue::new(&mut actor.layer)).changed();
                    ui.end_row();
                    ui.label("Start");
                    changed |= ui
                        .add(egui::DragValue::new(&mut actor.start).speed(0.1).range(0.0..=600.0))
                        .changed();
                    ui.end_row();
                    ui.label("Duration");
                    changed |= ui
                        .add(egui::DragValue::new(&mut actor.duration).speed(0.1).range(0.0..=600.0))
                        .changed();
                    ui.end_row();
                });
            changed |= ui.checkbox(&mut actor.flip, "Flip horizontally").changed();
            changed |= ui.checkbox(&mut actor.hidden, "Hidden").changed();
        }
        if changed {
            self.mark_dirty();
        }

        theme::section(ui, "Actions");
        let action_list: Vec<(String, String)> = if let Some(ch) = &character {
            if ch.kind == CharacterKind::Modular {
                catalog
                    .actions_for(Some(&ch.bodyshape))
                    .into_iter()
                    .map(|a| (a.id, a.name))
                    .collect()
            } else {
                catalog
                    .prebuilt(ch.prebuilt_id.as_deref().unwrap_or(""))
                    .map(|p| {
                        p.actions
                            .iter()
                            .map(|a| (a.id.clone(), a.name.clone()))
                            .collect()
                    })
                    .unwrap_or_default()
            }
        } else {
            Vec::new()
        };

        let cues_len = self.scene().actors[index].cues.len();
        let mut delete_cue = None;
        for ci in 0..cues_len {
            let mut cue_time = self.scene().actors[index].cues[ci].time;
            let mut cue_action = self.scene().actors[index].cues[ci].action_id.clone();
            let mut time_changed = false;
            let mut action_changed = false;
            ui.horizontal(|ui| {
                time_changed = ui
                    .add(egui::DragValue::new(&mut cue_time).speed(0.1).prefix("t="))
                    .changed();
                let current = action_list
                    .iter()
                    .find(|(id, _)| *id == cue_action)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| cue_action.clone());
                egui::ComboBox::from_id_salt(("cue_action", ci))
                    .selected_text(truncate(&current, 14))
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        for (aid, name) in &action_list {
                            if ui.selectable_label(cue_action == *aid, name).clicked() {
                                cue_action = aid.clone();
                                action_changed = true;
                            }
                        }
                    });
                if ui.small_button("x").clicked() {
                    delete_cue = Some(ci);
                }
            });
            if time_changed || action_changed {
                let cue = &mut self.scene_mut().actors[index].cues[ci];
                cue.time = cue_time;
                cue.action_id = cue_action;
                self.mark_dirty();
            }
        }
        if let Some(ci) = delete_cue {
            self.scene_mut().actors[index].cues.remove(ci);
            self.mark_dirty();
        }
        ui.horizontal(|ui| {
            let local = (self.time - self.scene().actors[index].start).max(0.0);
            if ui.button("+ Action cue").clicked() {
                let action = action_list
                    .first()
                    .map(|(id, _)| id.clone())
                    .unwrap_or_else(|| "stand".into());
                self.scene_mut().actors[index].cues.push(zapper_core::ActionCue {
                    time: local,
                    action_id: action,
                    facial_id: None,
                    looped: true,
                });
                self.mark_dirty();
            }
            if ui.button("Stand").clicked() {
                self.scene_mut().actors[index].cues.clear();
                self.scene_mut().actors[index].cues.push(zapper_core::ActionCue {
                    time: 0.0,
                    action_id: "stand".into(),
                    facial_id: None,
                    looped: true,
                });
                self.mark_dirty();
            }
        });

        theme::section(ui, "Speech");
        let speech_len = self.scene().actors[index].speech.len();
        let mut remove_speech = None;
        for si in 0..speech_len {
            let header = {
                let s = &self.scene().actors[index].speech[si];
                format!(
                    "{:.1}s · {}",
                    s.time,
                    truncate(if s.text.is_empty() { "(silent)" } else { &s.text }, 24)
                )
            };
            egui::CollapsingHeader::new(header)
                .id_salt(("speech", si))
                .show(ui, |ui| {
                    let cue = &mut self.scene_mut().actors[index].speech[si];
                    let mut dirty = false;
                    dirty |= ui
                        .add(
                            egui::TextEdit::multiline(&mut cue.text)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text("What does this character say?"),
                        )
                        .changed();
                    egui::Grid::new(("speech_grid", si))
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Time");
                            dirty |= ui
                                .add(egui::DragValue::new(&mut cue.time).speed(0.1).range(0.0..=600.0))
                                .changed();
                            ui.end_row();
                            ui.label("Length");
                            dirty |= ui
                                .add(egui::DragValue::new(&mut cue.duration).speed(0.1).range(0.1..=120.0))
                                .changed();
                            ui.end_row();
                            ui.label("Voice");
                            egui::ComboBox::from_id_salt(("voice", si))
                                .selected_text(if cue.voice.is_empty() { "en-us" } else { &cue.voice })
                                .show_ui(ui, |ui| {
                                    for v in [
                                        "en-us", "en-gb", "en-us+f3", "en-us+m3", "en-sc",
                                        "de", "fr", "es", "it", "pt",
                                    ] {
                                        if ui.selectable_label(cue.voice == v, v).clicked() {
                                            cue.voice = v.to_string();
                                            dirty = true;
                                        }
                                    }
                                });
                            ui.end_row();
                            ui.label("Pitch");
                            dirty |= ui
                                .add(egui::Slider::new(&mut cue.pitch, -40..=40))
                                .changed();
                            ui.end_row();
                            ui.label("Speed");
                            dirty |= ui
                                .add(egui::Slider::new(&mut cue.speed, -60..=60))
                                .changed();
                            ui.end_row();
                        });
                    ui.horizontal(|ui| {
                        if ui.button("Preview voice").clicked() {
                            let _ = zapper_audio::preview_speech(cue);
                        }
                        if ui.button("Remove").clicked() {
                            remove_speech = Some(si);
                        }
                    });
                    if dirty {
                        self.mark_dirty();
                    }
                });
        }
        if let Some(si) = remove_speech {
            self.scene_mut().actors[index].speech.remove(si);
            self.mark_dirty();
        }
        if ui.button("+ Speech line").clicked() {
            let local = (self.time - self.scene().actors[index].start).max(0.0);
            self.scene_mut().actors[index].speech.push(SpeechCue {
                time: local,
                duration: 3.0,
                text: "Hello!".into(),
                voice: "en-us".into(),
                pitch: 0,
                speed: 0,
                audio_file: None,
                estimate: false,
                show_bubble: true,
            });
            self.mark_dirty();
        }

        ui.add_space(14.0);
        if ui
            .add(egui::Button::new(RichText::new("Delete actor").color(DANGER)))
            .clicked()
        {
            self.delete_selected();
        }
    }

    fn prop_inspector(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(index) = self.scene().props.iter().position(|p| p.id == id) else {
            self.selected = Selection::None;
            return;
        };
        let name = self.scene().props[index].name.clone();
        ui.label(RichText::new(name).size(16.0).strong());
        theme::section(ui, "Prop");
        let mut changed = false;
        {
            let p = &mut self.scene_mut().props[index];
            egui::Grid::new("prop_grid")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("X");
                    changed |= ui.add(egui::DragValue::new(&mut p.x).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Y");
                    changed |= ui.add(egui::DragValue::new(&mut p.y).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Scale X");
                    changed |= ui
                        .add(egui::Slider::new(&mut p.scale_x, 0.1..=3.0))
                        .changed();
                    ui.end_row();
                    ui.label("Scale Y");
                    changed |= ui
                        .add(egui::Slider::new(&mut p.scale_y, 0.1..=3.0))
                        .changed();
                    ui.end_row();
                    ui.label("Rotation");
                    changed |= ui
                        .add(egui::Slider::new(&mut p.rotation, -180.0..=180.0))
                        .changed();
                    ui.end_row();
                    ui.label("Opacity");
                    changed |= ui
                        .add(egui::Slider::new(&mut p.opacity, 0.0..=1.0))
                        .changed();
                    ui.end_row();
                    ui.label("Layer");
                    changed |= ui.add(egui::DragValue::new(&mut p.layer)).changed();
                    ui.end_row();
                    ui.label("Start");
                    changed |= ui
                        .add(egui::DragValue::new(&mut p.start).speed(0.1).range(0.0..=600.0))
                        .changed();
                    ui.end_row();
                    ui.label("Duration");
                    changed |= ui
                        .add(egui::DragValue::new(&mut p.duration).speed(0.1).range(0.0..=600.0))
                        .changed();
                    ui.end_row();
                });
            changed |= ui.checkbox(&mut p.flip, "Flip").changed();
            changed |= ui.checkbox(&mut p.hidden, "Hidden").changed();
        }
        if changed {
            self.mark_dirty();
        }
        if ui.button("Delete prop").clicked() {
            self.delete_selected();
        }
    }

    fn effect_inspector(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(index) = self.scene().effects.iter().position(|e| e.id == id) else {
            self.selected = Selection::None;
            return;
        };
        let name = self.scene().effects[index].name.clone();
        ui.label(RichText::new(name).size(16.0).strong());
        theme::section(ui, "Effect");
        let mut changed = false;
        {
            let e = &mut self.scene_mut().effects[index];
            egui::Grid::new("effect_grid")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("X");
                    changed |= ui.add(egui::DragValue::new(&mut e.x).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Y");
                    changed |= ui.add(egui::DragValue::new(&mut e.y).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Scale");
                    changed |= ui.add(egui::Slider::new(&mut e.scale, 0.1..=3.0)).changed();
                    ui.end_row();
                    ui.label("Rotation");
                    changed |= ui
                        .add(egui::Slider::new(&mut e.rotation, -180.0..=180.0))
                        .changed();
                    ui.end_row();
                    ui.label("Opacity");
                    changed |= ui.add(egui::Slider::new(&mut e.opacity, 0.0..=1.0)).changed();
                    ui.end_row();
                    ui.label("Start");
                    changed |= ui
                        .add(egui::DragValue::new(&mut e.start).speed(0.1).range(0.0..=600.0))
                        .changed();
                    ui.end_row();
                    ui.label("Duration");
                    changed |= ui
                        .add(egui::DragValue::new(&mut e.duration).speed(0.1).range(0.0..=600.0))
                        .changed();
                    ui.end_row();
                });
        }
        if changed {
            self.mark_dirty();
        }
        if ui.button("Delete effect").clicked() {
            self.delete_selected();
        }
    }

    fn bubble_inspector(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(index) = self.scene().bubbles.iter().position(|b| b.id == id) else {
            self.selected = Selection::None;
            return;
        };
        ui.label(RichText::new("Bubble").size(16.0).strong());
        theme::section(ui, "Style & text");
        let mut changed = false;
        {
            let b = &mut self.scene_mut().bubbles[index];
            egui::ComboBox::from_id_salt("bubble_kind")
                .selected_text(bubble_kind_name(b.kind))
                .width(160.0)
                .show_ui(ui, |ui| {
                    for k in [
                        BubbleKind::Speech,
                        BubbleKind::Thought,
                        BubbleKind::Shout,
                        BubbleKind::Caption,
                        BubbleKind::Sign,
                        BubbleKind::Blank,
                    ] {
                        if ui.selectable_label(b.kind == k, bubble_kind_name(k)).clicked() {
                            b.kind = k;
                            changed = true;
                        }
                    }
                });
            changed |= ui
                .add(
                    egui::TextEdit::multiline(&mut b.text)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Bubble text"),
                )
                .changed();
            egui::Grid::new("bubble_grid")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("X");
                    changed |= ui.add(egui::DragValue::new(&mut b.x).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Y");
                    changed |= ui.add(egui::DragValue::new(&mut b.y).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Width");
                    changed |= ui
                        .add(egui::DragValue::new(&mut b.w).speed(1.0).range(40.0..=520.0))
                        .changed();
                    ui.end_row();
                    ui.label("Height");
                    changed |= ui
                        .add(egui::DragValue::new(&mut b.h).speed(1.0).range(32.0..=300.0))
                        .changed();
                    ui.end_row();
                    ui.label("Font size");
                    changed |= ui
                        .add(egui::DragValue::new(&mut b.font_size).speed(0.5).range(8.0..=48.0))
                        .changed();
                    ui.end_row();
                    ui.label("Tail X");
                    changed |= ui.add(egui::DragValue::new(&mut b.tail_x).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Tail Y");
                    changed |= ui.add(egui::DragValue::new(&mut b.tail_y).speed(1.0)).changed();
                    ui.end_row();
                    ui.label("Layer");
                    changed |= ui.add(egui::DragValue::new(&mut b.layer)).changed();
                    ui.end_row();
                    ui.label("Start");
                    changed |= ui
                        .add(egui::DragValue::new(&mut b.start).speed(0.1).range(0.0..=600.0))
                        .changed();
                    ui.end_row();
                    ui.label("Duration");
                    changed |= ui
                        .add(egui::DragValue::new(&mut b.duration).speed(0.1).range(0.1..=600.0))
                        .changed();
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                ui.label("Fill");
                let mut c = theme::color32(&b.color, Color32::WHITE);
                if ui.color_edit_button_srgba(&mut c).changed() {
                    b.color = theme::hex(c);
                    changed = true;
                }
                ui.label("Text");
                let mut tc = theme::color32(&b.text_color, Color32::BLACK);
                if ui.color_edit_button_srgba(&mut tc).changed() {
                    b.text_color = theme::hex(tc);
                    changed = true;
                }
                ui.label("Line");
                let mut oc = theme::color32(&b.outline, Color32::BLACK);
                if ui.color_edit_button_srgba(&mut oc).changed() {
                    b.outline = theme::hex(oc);
                    changed = true;
                }
            });
            changed |= ui.checkbox(&mut b.hidden, "Hidden").changed();
        }
        if changed {
            self.mark_dirty();
        }
        if ui.button("Delete bubble").clicked() {
            self.delete_selected();
        }
    }

    // -- UI: stage ---------------------------------------------------------

    fn stage_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(BG).inner_margin(egui::Margin::same(12)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button(if self.playing { "Pause" } else { "Play" })
                        .clicked()
                    {
                        self.playing = !self.playing;
                    }
                    if ui.button("Stop").clicked() {
                        self.playing = false;
                        self.time = 0.0;
                        self.stage_dirty = true;
                    }
                    if ui.button("Audio").on_hover_text("Preview the mixed soundtrack").clicked() {
                        self.preview_audio();
                    }
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{} / {}",
                            format_time(self.time),
                            format_time(self.duration())
                        ))
                        .monospace()
                        .color(MUTED),
                    );
                    ui.separator();
                    let scene_names: Vec<String> = self
                        .project
                        .scenes
                        .iter()
                        .enumerate()
                        .map(|(i, s)| if s.name.is_empty() { format!("Scene {}", i + 1) } else { s.name.clone() })
                        .collect();
                    egui::ComboBox::from_id_salt("scene_pick")
                        .selected_text(
                            scene_names
                                .get(self.scene_index)
                                .cloned()
                                .unwrap_or_default(),
                        )
                        .show_ui(ui, |ui| {
                            for (i, name) in scene_names.iter().enumerate() {
                                if ui
                                    .selectable_label(self.scene_index == i, name)
                                    .clicked()
                                {
                                    self.scene_index = i;
                                    self.time = 0.0;
                                    self.stage_dirty = true;
                                }
                            }
                        });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        theme::muted(ui, format!("{}×{} · 24 fps", 550, 360));
                    });
                });
                ui.add_space(6.0);

                let avail = ui.available_size();
                let size = fit_size(avail, 550.0 / 360.0);
                let (outer, _) = ui.allocate_exact_size(avail, Sense::hover());
                let image_rect = Rect::from_center_size(outer.center(), size);
                ui.painter().rect_filled(
                    image_rect.expand(3.0),
                    6.0,
                    Color32::from_rgb(9, 11, 15),
                );
                if let Some(tex) = self.stage_texture.clone() {
                    ui.painter().image(
                        tex.id(),
                        image_rect,
                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().rect_filled(image_rect, 4.0, Color32::WHITE);
                }
                let response = ui.interact(
                    image_rect,
                    ui.make_persistent_id("stage_hit"),
                    Sense::click_and_drag(),
                );
                if response.drag_started() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let x = (pos.x - image_rect.left()) / image_rect.width() * 550.0;
                        let y = (pos.y - image_rect.top()) / image_rect.height() * 360.0;
                        self.selected = self.hit_test(x, y);
                    }
                }
                if response.dragged() {
                    self.apply_drag(response.drag_delta(), image_rect.width());
                }
                if response.clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let x = (pos.x - image_rect.left()) / image_rect.width() * 550.0;
                        let y = (pos.y - image_rect.top()) / image_rect.height() * 360.0;
                        self.selected = self.hit_test(x, y);
                    }
                }
                if let Some(r) = self.selection_rect() {
                    let scale = image_rect.width() / 550.0;
                    let screen = Rect::from_min_max(
                        egui::pos2(
                            image_rect.left() + r.left() * scale,
                            image_rect.top() + r.top() * scale,
                        ),
                        egui::pos2(
                            image_rect.left() + r.right() * scale,
                            image_rect.top() + r.bottom() * scale,
                        ),
                    );
                    ui.painter().rect_stroke(
                        screen,
                        2.0,
                        Stroke::new(1.5, ACCENT),
                        egui::StrokeKind::Outside,
                    );
                }
                if self.scene().actors.is_empty() && self.scene().props.is_empty() {
                    ui.painter().text(
                        image_rect.center() + egui::vec2(0.0, 0.0),
                        egui::Align2::CENTER_CENTER,
                        "Choose a character or background from the Assets tray",
                        egui::FontId::proportional(14.0),
                        Color32::from_rgb(120, 128, 145),
                    );
                }
            });
    }

    // -- UI: modals --------------------------------------------------------

    fn modals(&mut self, ctx: &egui::Context) {
        self.open_modal(ctx);
        self.export_modal(ctx);
        self.help_modal(ctx);
        self.settings_modal(ctx);

        if self.confirm_new {
            let mut open = true;
            egui::Window::new("Start a new video?")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("The current project will be discarded unless you save it first.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::accent_button("New video")).clicked() {
                            self.new_project_here();
                            self.confirm_new = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_new = false;
                        }
                    });
                });
            if !open {
                self.confirm_new = false;
            }
        }

        if let Some(err) = self.startup_error.clone() {
            egui::Window::new("Asset store not found")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(RichText::new(&err).color(DANGER));
                    ui.add_space(6.0);
                    ui.label("Set ZAPPER_ASSETS to the Wrapper: Offline store folder.");
                    ui.label("Example:");
                    ui.code("/path/to/wrapper-offline/resources/static/store/<id>");
                    ui.add_space(6.0);
                    if ui.button("Retry").clicked() {
                        if let Ok(store) = AssetStore::require_default() {
                            self.startup_error = None;
                            self.store = store.clone();
                            self.catalogs = CatalogCache::new(store);
                            if let Some(s) = self.catalogs.summaries().first() {
                                let id = s.id.clone();
                                self.load_theme(&id);
                            }
                        }
                    }
                });
        }
    }

    fn open_modal(&mut self, ctx: &egui::Context) {
        if !self.show_open {
            return;
        }
        let mut open = true;
        let mut chosen: Option<PathBuf> = None;
        egui::Window::new("Open project")
            .open(&mut open)
            .default_width(460.0)
            .collapsible(false)
            .show(ctx, |ui| {
                let dir = projects_dir();
                let mut files = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let path = e.path();
                        if path.extension().map(|x| x == "json").unwrap_or(false) {
                            files.push(path);
                        }
                    }
                }
                files.sort_by_key(|p| {
                    std::fs::metadata(p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(u64::MAX)
                });
                if files.is_empty() {
                    theme::muted(ui, "No saved projects yet. Save one from the toolbar.");
                }
                for path in files {
                    let label = path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if ui
                        .add_sized([ui.available_width(), 28.0], egui::Button::new(label))
                        .clicked()
                    {
                        chosen = Some(path);
                    }
                }
            });
        if let Some(path) = chosen {
            self.load_project(&path);
        }
        if !open {
            self.show_open = false;
        }
    }

    fn export_modal(&mut self, ctx: &egui::Context) {
        if !self.show_export {
            return;
        }
        let mut open = true;
        egui::Window::new("Export video")
            .open(&mut open)
            .default_width(430.0)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(RichText::new("MP4 · H.264 + AAC").color(MUTED).size(12.0));
                ui.add_space(6.0);
                if !self.export_ui.running {
                    ui.horizontal(|ui| {
                        if ui.button("720p").clicked() {
                            self.export_ui.width = 1100;
                            self.export_ui.height = 720;
                        }
                        if ui.button("1080p").clicked() {
                            self.export_ui.width = 1650;
                            self.export_ui.height = 1080;
                        }
                        if ui.button("Classic").clicked() {
                            self.export_ui.width = 550;
                            self.export_ui.height = 360;
                        }
                    });
                    egui::Grid::new("export_grid")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Width");
                            ui.add(egui::DragValue::new(&mut self.export_ui.width).range(64..=3840));
                            ui.end_row();
                            ui.label("Height");
                            ui.add(egui::DragValue::new(&mut self.export_ui.height).range(64..=2160));
                            ui.end_row();
                            ui.label("FPS");
                            ui.add(egui::DragValue::new(&mut self.export_ui.fps).range(1..=60));
                            ui.end_row();
                            ui.label("Quality");
                            ui.add(egui::Slider::new(&mut self.export_ui.crf, 12..=32).text("CRF"));
                            ui.end_row();
                            ui.label("Preset");
                            egui::ComboBox::from_id_salt("x264_preset")
                                .selected_text(&self.export_ui.preset)
                                .show_ui(ui, |ui| {
                                    for p in [
                                        "ultrafast", "superfast", "veryfast", "faster", "fast",
                                        "medium", "slow", "slower",
                                    ] {
                                        if ui
                                            .selectable_label(self.export_ui.preset == p, p)
                                            .clicked()
                                        {
                                            self.export_ui.preset = p.into();
                                        }
                                    }
                                });
                            ui.end_row();
                        });
                    ui.checkbox(&mut self.export_ui.include_audio, "Include audio track");
                    ui.horizontal(|ui| {
                        ui.label("File");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.export_ui.path)
                                .desired_width(300.0),
                        );
                    });
                    ui.add_space(8.0);
                    if ui.add(theme::accent_button("Start export")).clicked() {
                        self.start_export();
                    }
                } else {
                    ui.label("Rendering frames…");
                    ui.add(
                        egui::ProgressBar::new(self.export_ui.progress)
                            .show_percentage()
                            .desired_width(380.0),
                    );
                    theme::muted(
                        ui,
                        "Zapper is piping RGBA frames into FFmpeg. This stays offline.",
                    );
                }
                if let Some(result) = &self.export_ui.result {
                    ui.add_space(6.0);
                    match result {
                        Ok(path) => {
                            ui.label(RichText::new(format!("Exported {path}")).color(CYAN));
                        }
                        Err(e) => {
                            ui.label(RichText::new(e).color(DANGER));
                        }
                    }
                }
            });
        if !open {
            self.show_export = false;
        }
    }

    fn help_modal(&mut self, ctx: &egui::Context) {
        if !self.show_help {
            return;
        }
        let mut open = true;
        egui::Window::new("Zapper help")
            .open(&mut open)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label(RichText::new("A Flash-free GoAnimate studio").strong());
                ui.add_space(4.0);
                ui.label(
                    "Zapper imports classic Wrapper: Offline assets, rebuilds characters and \
                     scenes with its own Rust engine, and exports with FFmpeg.",
                );
                ui.add_space(8.0);
                theme::section(ui, "Shortcuts");
                egui::Grid::new("help_shortcuts")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Space");
                        ui.label("Play / pause");
                        ui.end_row();
                        ui.label("Ctrl+S");
                        ui.label("Save project");
                        ui.end_row();
                        ui.label("Delete");
                        ui.label("Remove selected object");
                        ui.end_row();
                    });
                ui.add_space(8.0);
                theme::section(ui, "Workflow");
                ui.label("1. Pick a theme in the toolbar.");
                ui.label("2. Add a background and characters from Assets.");
                ui.label("3. Drag on the stage, edit actions and speech in Inspector.");
                ui.label("4. Add sounds and bubbles at the playhead.");
                ui.label("5. Export an MP4 with mixed audio.");
                ui.add_space(8.0);
                ui.label(
                    RichText::new("No Adobe Flash, Flash Player, ActionScript or Ruffle is used.")
                        .color(CYAN)
                        .size(12.0),
                );
            });
        if !open {
            self.show_help = false;
        }
    }

    fn settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        egui::Window::new("Settings")
            .open(&mut open)
            .default_width(420.0)
            .show(ctx, |ui| {
                theme::section(ui, "Asset store");
                ui.label(self.store.root().display().to_string());
                ui.horizontal(|ui| {
                    if ui.button("Clear render caches").clicked() {
                        self.renderer.clear_caches();
                        self.thumbnails.clear();
                        self.stage_dirty = true;
                    }
                    if ui.button("Clear audio cache").clicked() {
                        let dir = AssetStore::cache_dir().join("audio");
                        let _ = std::fs::remove_dir_all(&dir);
                    }
                });
                theme::section(ui, "About");
                ui.label("Zapper 0.1 · Rust + egui + tiny-skia");
                ui.label(format!(
                    "{} themes found · {} cast · {} scenes",
                    self.catalogs.summaries().len(),
                    self.project.cast.len(),
                    self.project.scenes.len()
                ));
            });
        if !open {
            self.show_settings = false;
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::default()
                    .fill(Color32::from_rgb(20, 24, 32))
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let alpha = ((self.status_at.elapsed().as_secs_f32() - 6.0).max(0.0) / 2.0);
                    let color = Color32::from_rgba_unmultiplied(
                        MUTED.r(),
                        MUTED.g(),
                        MUTED.b(),
                        ((1.0 - alpha).clamp(0.0, 1.0) * 255.0) as u8,
                    );
                    ui.label(RichText::new(&self.status).color(color).size(12.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        theme::muted(
                            ui,
                            format!(
                                "{} objects · {} cast · offline",
                                self.scene().actors.len() + self.scene().props.len() + self.scene().bubbles.len(),
                                self.project.cast.len()
                            ),
                        );
                    });
                });
            });
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let (space, save, delete) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.modifiers.command && i.key_pressed(egui::Key::S),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
            )
        });
        if space {
            self.playing = !self.playing;
        }
        if save {
            self.save_project();
        }
        if delete {
            self.delete_selected();
        }
    }
}

impl eframe::App for ZapperApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_export(ctx);
        self.keyboard(ctx);
        self.advance(ctx);
        self.top_bar(ctx);

        if self.mode == Mode::Maker {
            self.status_bar(ctx);
            self.asset_panel(ctx);
            self.inspector(ctx);
            egui::TopBottomPanel::bottom("timeline_panel")
                .resizable(true)
                .default_height(196.0)
                .height_range(120.0..=420.0)
                .frame(theme::panel_frame())
                .show(ctx, |ui| self.timeline_ui(ui, ctx));
            self.stage_panel(ctx);
        } else {
            self.status_bar(ctx);
            self.creator_ui(ctx);
        }

        self.modals(ctx);
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn new_project(catalog: &ThemeCatalog) -> Project {
    let mut project = Project {
        theme_id: catalog.id.clone(),
        title: "Untitled video".into(),
        ..Default::default()
    };
    let mut scene = Scene {
        name: "Scene 1".into(),
        duration: 8.0,
        ..Default::default()
    };
    let bg_entry = catalog
        .backgrounds
        .iter()
        .find(|b| b.is_default)
        .or_else(|| catalog.backgrounds.first());
    if let Some(bg) = bg_entry {
        scene.background = Some(SceneBackground {
            asset_id: bg.id.clone(),
            name: bg.name.clone(),
            file: Some(bg.file.clone()),
            color: Some("#DCE6F0".into()),
            composite: bg.composite.clone(),
            colors: Default::default(),
        });
    }
    if let Some(ch) = default_character(catalog) {
        project.ensure_cast(ch.clone());
        let mut actor = Actor::new(&ch, 1);
        actor.x = 275.0;
        actor.y = 325.0;
        scene.actors.push(actor);
    }
    project.scenes = vec![scene];
    project
}

fn dummy_store() -> AssetStore {
    let dir = AssetStore::cache_dir().join("empty-store");
    let _ = std::fs::create_dir_all(dir.join("cc_store"));
    let _ = std::fs::write(
        dir.join("themelist.xml"),
        r#"<?xml version="1.0" encoding="utf-8"?><themelist></themelist>"#,
    );
    AssetStore::open(&dir).unwrap_or_else(|_| {
        AssetStore::open(".").expect("current directory must be usable as a fallback store")
    })
}

fn projects_dir() -> PathBuf {
    AssetStore::app_data_dir().join("projects")
}

fn default_export_path() -> String {
    let dir = AssetStore::app_data_dir().join("exports");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("zapper-video.mp4").display().to_string()
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == ' ' || ch == '-' || ch == '_') && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "untitled".into()
    } else {
        out.chars().take(60).collect()
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn bubble_kind_name(kind: BubbleKind) -> &'static str {
    match kind {
        BubbleKind::Speech => "Speech",
        BubbleKind::Thought => "Thought",
        BubbleKind::Shout => "Shout",
        BubbleKind::Caption => "Caption",
        BubbleKind::Sign => "Sign",
        BubbleKind::Blank => "Blank",
    }
}

fn fit_size(avail: Vec2, aspect: f32) -> Vec2 {
    let width = avail.x.min(avail.y * aspect).max(80.0);
    Vec2::new(width, width / aspect)
}

impl Selection {
    pub(crate) fn actor_id(&self) -> Option<&str> {
        self.is_actor()
    }
}

