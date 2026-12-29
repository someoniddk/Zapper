//! The Zapper desktop editor shell.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, TextureHandle, Vec2};
use zapper_assets::catalog::{default_character, CatalogCache};
use zapper_assets::store::AssetStore;
use zapper_core::{
    format_time, Actor, AssetEntry, AssetKind, Bubble, BubbleKind, Character, CharacterKind, EffectObject,
    Project, PropObject, Scene, SceneBackground, ScriptedEffect, SoundClip, ThemeCatalog,
};
use zapper_export::{export_project, ExportOptions};
use zapper_render::StageRenderer;

use crate::creator::CreatorState;
use crate::edit::{self, Copied, NEW_SCENE};
use crate::fonts::FontUi;
use crate::history::History;
use crate::library::CharacterLibrary;
use crate::movie_import::{ImportUi, Imported};
use crate::playback::Soundtrack;
use crate::prefs::{write_atomic, Prefs};
use crate::stage_ui::{AddScene, Ghost, StageDrag, View};
use crate::theme::{self, BG, MUTED, NAVY};
use crate::thumbs::Thumbnails;
use crate::timeline::{Grabbed, Lanes, SceneCards};
use crate::tray::{blank_effect, effect_name, CameraMove, TrayItem};
use crate::voice::{Audition, VoiceUi};
use crate::waves::Waves;

/// What Zapper leaves on the desktop's clipboard, so Ctrl+V reaches it.
pub(crate) const CLIP_TEXT: &str = "Zapper clip";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    None,
    /// The settings of the open scene.
    Scene,
    /// The whole backdrop of the open scene.
    Backdrop,
    /// One of the drawings in it, by its depth.
    BackdropPart(u16),
    /// One of the open scene's camera shots.
    Camera(usize),
    Actor(String),
    Prop(String),
    Bubble(String),
    Effect(String),
    Sound(String),
}

/// Something that replaces the open project, so it has to wait until unsaved
/// work is dealt with.
#[derive(Clone, Debug)]
pub(crate) enum Pending {
    New,
    Open(PathBuf),
    Import(PathBuf),
    Quit,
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

/// Tabs of the character and prop settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelTab {
    Actions,
    Voice,
    Moves,
    More,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Maker,
    Creator,
}

pub(crate) struct ExportUi {
    pub running: bool,
    pub progress: f32,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub preset: String,
    pub crf: u32,
    pub include_audio: bool,
    pub rx: Option<mpsc::Receiver<ExportMessage>>,
    pub result: Option<Result<String, String>>,
}

pub(crate) enum ExportMessage {
    Progress(f32),
    Done(Result<String, String>),
}

/// The desktop application.
pub struct ZapperApp {
    pub(crate) store: AssetStore,
    pub(crate) catalogs: CatalogCache,
    /// The theme of the video.
    pub(crate) catalog: Arc<ThemeCatalog>,
    /// The theme the tray shows, which can be another: a video mixes themes.
    /// Its backgrounds, props, sounds and effects are named the way the video
    /// names them (see [`shelf_view`]).
    pub(crate) shelf: Arc<ThemeCatalog>,
    /// Other themes as the video names their things, made when first needed.
    views: HashMap<String, Arc<ThemeCatalog>>,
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

    pub(crate) stage_texture: Option<TextureHandle>,
    pub(crate) stage_dirty: bool,
    /// Scene frame currently on the stage texture.
    pub(crate) rendered_frame: i64,
    /// Pixel size the stage is drawn at.
    pub(crate) stage_px: (u32, u32),
    /// How much is shown around the screen, in stage units.
    pub(crate) stage_margin: f32,
    pub(crate) stage_zoom: f32,
    pub(crate) stage_pan: Vec2,
    /// The part of the window the stage is in.
    pub(crate) stage_area: Rect,
    pub(crate) view: View,
    pub(crate) through_camera: bool,
    pub(crate) stage_drag: Option<StageDrag>,
    pub(crate) ghosts: [Option<Ghost>; 2],
    /// A tray picture being dragged to the stage.
    pub(crate) carried: Option<(TrayItem, Option<TextureHandle>)>,
    pub(crate) clipboard: Option<Copied>,

    /// The open group of each tray tab.
    pub(crate) tray_group: [usize; 6],
    pub(crate) panel_tab: PanelTab,
    pub(crate) action_group: usize,
    /// An action under the pointer, shown on the stage until it moves away:
    /// actor, action and when it began.
    pub(crate) tryout: Option<(String, String, Instant)>,
    pub(crate) tryout_next: Option<(String, String)>,
    /// When the backdrop was last drawn while the movie stands still, and how
    /// long it has been running on.
    pub(crate) idle: (Instant, f32),
    /// The last time the mouse or keyboard was used.
    touched: Instant,
    pub(crate) action_search: String,

    pub(crate) timeline_objects: bool,
    pub(crate) scene_cards: SceneCards,
    pub(crate) grabbed: Option<Grabbed>,
    pub(crate) lanes: Lanes,
    pub(crate) waves: Waves,
    pub(crate) voice: VoiceUi,
    pub(crate) audition: Audition,
    pub(crate) fonts: FontUi,

    pub(crate) logo: TextureHandle,
    pub(crate) library: CharacterLibrary,
    /// A library character waiting for "delete" to be confirmed.
    pub(crate) forget: Option<Character>,
    pub(crate) preview_open: bool,
    pub(crate) thumbs: Thumbnails,
    pub(crate) prefs: Prefs,
    pub(crate) history: History,
    pub(crate) soundtrack: Soundtrack,
    /// When playback started and from which time; `None` until sound is ready.
    pub(crate) play_clock: Option<(Instant, f32)>,
    pub(crate) project_path: Option<PathBuf>,
    pub(crate) import_ui: ImportUi,
    pub(crate) import_notes: Vec<String>,
    pub(crate) pending: Option<Pending>,
    pub(crate) quitting: bool,

    pub(crate) status: String,
    pub(crate) status_at: Instant,
    pub(crate) startup_error: Option<String>,

    pub(crate) show_open: bool,
    pub(crate) show_export: bool,
    pub(crate) show_settings: bool,
    pub(crate) show_help: bool,
    pub(crate) export_ui: ExportUi,
}

impl ZapperApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::with_context(&cc.egui_ctx)
    }

    pub(crate) fn with_context(ctx: &egui::Context) -> Self {
        theme::configure(ctx);
        let prefs = Prefs::load();
        ctx.set_zoom_factor(prefs.ui_scale);
        // Tests never talk to anybody.
        zapper_audio::online::allow(prefs.original_voices && !cfg!(test));
        let thumbs = Thumbnails::new(ctx);
        let wanted = std::env::var("ZAPPER_THEME").ok();
        let (store, startup_error) = match AssetStore::require_default() {
            Ok(s) => (s, None),
            Err(e) => (dummy_store(), Some(e.to_string())),
        };
        let catalogs = CatalogCache::new(store.clone());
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

        let mut history = History::default();
        history.reset(&project);

        Self {
            store,
            catalogs,
            shelf: catalog.clone(),
            views: HashMap::new(),
            catalog,
            renderer,
            project,
            scene_index: 0,
            time: 0.0,
            playing: false,
            selected: Selection::None,
            timeline_zoom: 78.0,
            tray: TrayTab::Backgrounds,
            search: String::new(),
            mode: if start_creator { Mode::Creator } else { Mode::Maker },
            creator,
            stage_texture: None,
            stage_dirty: true,
            rendered_frame: -1,
            stage_px: (825, 540),
            stage_margin: 0.0,
            stage_zoom: 1.0,
            stage_pan: Vec2::ZERO,
            stage_area: Rect::NOTHING,
            view: View::default(),
            through_camera: false,
            stage_drag: None,
            ghosts: [None, None],
            carried: None,
            clipboard: None,
            tray_group: [0; 6],
            panel_tab: PanelTab::Actions,
            action_group: 0,
            tryout: None,
            tryout_next: None,
            idle: (Instant::now(), 0.0),
            touched: Instant::now(),
            action_search: String::new(),
            timeline_objects: false,
            scene_cards: SceneCards::default(),
            grabbed: None,
            lanes: Lanes::default(),
            waves: Waves::new(ctx),
            voice: VoiceUi::default(),
            audition: Audition::default(),
            fonts: FontUi::default(),
            logo: theme::logo(ctx),
            library: CharacterLibrary::load(),
            forget: None,
            preview_open: false,
            thumbs,
            prefs,
            history,
            soundtrack: Soundtrack::new(),
            play_clock: None,
            project_path: None,
            import_ui: ImportUi::default(),
            import_notes: Vec::new(),
            pending: None,
            quitting: false,
            status: "Welcome to Zapper.".into(),
            status_at: Instant::now(),
            startup_error,
            show_open: false,
            show_export: false,
            show_settings: false,
            show_help: false,
            export_ui: ExportUi {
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

    pub(crate) fn duration(&self) -> f32 {
        self.project.duration().max(0.1)
    }

    /// Scene-local time at the playhead. Objects and cues use this clock.
    pub(crate) fn local_time(&self) -> f32 {
        let start = self.project.scene_start(self.scene_index);
        (self.time - start).clamp(0.0, self.scene().duration.max(0.0))
    }

    pub(crate) fn go_to_scene(&mut self, index: usize) {
        self.scene_index = index.min(self.project.scenes.len().saturating_sub(1));
        self.selected = Selection::None;
        self.seek(self.project.scene_start(self.scene_index));
    }

    /// Move the playhead. Playback carries on from the new place.
    pub(crate) fn seek(&mut self, time: f32) {
        self.time = time;
        self.play_clock = None;
        self.soundtrack.stop();
        self.stage_dirty = true;
    }

    /// Asset store including files bundled with the open movie.
    pub(crate) fn project_store(&self) -> AssetStore {
        match &self.project.assets_root {
            Some(root) => self.store.with_extra_root(root),
            None => self.store.clone(),
        }
    }

    /// Replace the open project. The theme catalog must match the project.
    fn activate(&mut self, project: Project, catalog: Arc<ThemeCatalog>, path: Option<PathBuf>) {
        if catalog.id != self.catalog.id {
            self.creator = CreatorState::new(&catalog, &self.store);
            self.thumbs.clear();
        }
        self.catalog = catalog.clone();
        self.shelf = catalog.clone();
        self.views.clear();
        self.project = project;
        if self.project.scenes.is_empty() {
            self.project.scenes.push(Scene::default());
        }
        self.renderer = StageRenderer::new(self.project_store(), catalog);
        self.project_path = path;
        self.playing = false;
        self.preview_open = false;
        self.stage_drag = None;
        self.audition.stop();
        self.mode = Mode::Maker;
        self.selected = Selection::None;
        self.scene_index = 0;
        self.seek(0.0);
        self.history.reset(&self.project);
        self.set_export_height(720);
        // Have the sound ready before the user presses Play.
        self.prepare_soundtrack();
    }

    pub(crate) fn prepare_soundtrack(&mut self) {
        let store = self.project_store();
        self.soundtrack.prepare(&self.project, &store, &self.catalog);
    }

    /// Run an action that discards the open project, asking first when there
    /// is unsaved work.
    pub(crate) fn request(&mut self, action: Pending, ctx: &egui::Context) {
        if self.history.is_unsaved(&self.project) {
            self.pending = Some(action);
        } else {
            self.run_pending(action, ctx);
        }
    }

    pub(crate) fn run_pending(&mut self, action: Pending, ctx: &egui::Context) {
        match action {
            Pending::New => {
                // In the theme the tray shows, as the original made new videos.
                let catalog = self.catalogs.get(&self.shelf.id).unwrap_or_else(|_| self.catalog.clone());
                self.activate(new_project(&catalog), catalog, None);
                self.set_status("New video created.");
            }
            Pending::Open(path) => self.load_project(&path),
            Pending::Import(path) => self.import_ui.start(path, ctx),
            Pending::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Show another theme in the tray. What it adds joins the same video.
    pub(crate) fn show_theme(&mut self, theme_id: &str) {
        match self.catalogs.get(theme_id) {
            Ok(catalog) => {
                self.shelf = self.view_of(&catalog);
                self.search.clear();
                if self.mode == Mode::Creator {
                    self.creator = CreatorState::new(&self.shelf, &self.store);
                }
                self.set_status(format!("Showing the {} theme.", catalog.name));
            }
            Err(e) => self.set_status(format!("Could not load theme '{theme_id}': {e}")),
        }
    }

    /// A prop as the video names it, named the way theme `to` does: its own
    /// files plainly, any other theme's as `theme.file`.
    pub(crate) fn rebase(&self, id: &str, to: &str) -> String {
        let home = self.catalog.id.as_str();
        let qualified = id.split_once('.').filter(|(t, rest)| rest.contains('.') && self.store.theme_dir(t).is_dir());
        if let Some((theme, rest)) = qualified {
            return if theme == to { rest.to_string() } else { id.to_string() };
        }
        if home == to {
            return id.to_string();
        }
        let common = self.store.theme_dir("common");
        let found = self.store.resolve_theme_asset(home, AssetKind::Prop, id);
        let from = if found.is_some_and(|p| p.starts_with(&common)) { "common" } else { home };
        format!("{from}.{id}")
    }

    /// A theme with its things named the way the video names them.
    pub(crate) fn view_of(&mut self, catalog: &Arc<ThemeCatalog>) -> Arc<ThemeCatalog> {
        if catalog.id == self.catalog.id {
            return self.catalog.clone();
        }
        let (store, home) = (&self.store, &self.catalog.id);
        let view = self.views.entry(catalog.id.clone());
        view.or_insert_with(|| Arc::new(shelf_view(store, catalog, home))).clone()
    }

    /// The theme a character comes from, or the video's.
    pub(crate) fn catalog_of(&self, character: &Character) -> Arc<ThemeCatalog> {
        self.renderer.catalog_for(character)
    }

    /// An item of the video's theme, or of another named `theme.file`, with
    /// its id as the video uses it.
    pub(crate) fn find_entry(&self, kind: AssetKind, id: &str) -> Option<AssetEntry> {
        let list = |c: &ThemeCatalog| -> Vec<AssetEntry> {
            match kind {
                AssetKind::Background => c.composites.iter().chain(&c.backgrounds).cloned().collect(),
                AssetKind::Prop => c.props.clone(),
                AssetKind::Sound => c.sounds.clone(),
                AssetKind::Effect => c.effects.clone(),
                _ => Vec::new(),
            }
        };
        let same = |e: &AssetEntry, id: &str| e.id == id || (!e.file.is_empty() && e.file == id);
        if let Some(e) = list(&self.catalog).into_iter().find(|e| same(e, id)) {
            return Some(e);
        }
        let (theme, rest) = id.split_once('.')?;
        if !self.store.theme_dir(theme).is_dir() {
            return None;
        }
        let other = self.catalogs.get(theme).ok()?;
        let mut e = list(&other).into_iter().find(|e| same(e, rest))?;
        e.id = id.to_string();
        if !e.file.is_empty() {
            e.file = format!("{theme}.{}", e.file);
        }
        Some(e)
    }

    pub(crate) fn load_theme(&mut self, theme_id: &str) {
        match self.catalogs.get(theme_id) {
            Ok(catalog) => {
                self.activate(new_project(&catalog), catalog.clone(), None);
                self.set_status(format!("Loaded {} theme.", catalog.name));
            }
            Err(e) => self.set_status(format!("Could not load theme '{theme_id}': {e}")),
        }
    }

    fn finish_import(&mut self, movie: Imported) {
        let catalog = match self.catalogs.get(&movie.project.theme_id) {
            Ok(c) => c,
            Err(e) => {
                self.import_ui.open = true;
                self.import_ui.error = Some(format!(
                    "This movie uses the '{}' theme, which is not installed: {e}",
                    movie.project.theme_id
                ));
                return;
            }
        };
        self.activate(movie.project, catalog, None);
        // It exists only in memory until the user saves it.
        self.history.reset_unsaved(&self.project);
        self.prefs.import_dir = Some(self.import_ui.dir().to_path_buf());
        let _ = self.prefs.save();
        self.set_status(format!(
            "Imported \"{}\": {} scenes, {}.",
            self.project.title,
            self.project.scenes.len(),
            format_time(self.duration())
        ));
        self.import_notes = movie.warnings;
    }

    pub(crate) fn undo_redo(&mut self, redo: bool) {
        let result = if redo {
            self.history.redo(&self.project)
        } else {
            self.history.undo(&self.project)
        };
        let Some(project) = result else {
            self.set_status(if redo { "Nothing to redo." } else { "Nothing to undo." });
            return;
        };
        self.project = project;
        self.playing = false;
        self.stage_drag = None;
        // Stay at the same place in the movie, even if a scene came or went.
        self.scene_index = self.scene_index.min(self.project.scenes.len().saturating_sub(1));
        let start = self.project.scene_start(self.scene_index);
        let end = start + self.scene().duration;
        if self.time < start || self.time >= end {
            self.time = start;
        }
        self.stage_dirty = true;
        self.set_status(if redo { "Redone." } else { "Undone." });
    }

    pub(crate) fn stage_size(&self) -> (f32, f32) {
        (
            self.project.width.max(1) as f32,
            self.project.height.max(1) as f32,
        )
    }

    // -- Adding and removing -----------------------------------------------

    /// Put something from the tray into the scene, where it was dropped or at
    /// its usual place.
    pub(crate) fn add_item(&mut self, item: TrayItem, at: Option<(f32, f32)>) {
        match item {
            TrayItem::Background(entry) => self.set_background(&entry),
            TrayItem::Character(character) => self.add_character(*character),
            TrayItem::Prop(entry) => {
                // Dropped on a character, it goes into their hand or on their
                // head.
                let on = at.map(|(x, y)| self.hit_test(x, y));
                if let Some(Selection::Actor(id)) = on {
                    let character = self.scene().actor(&id).and_then(|a| self.project.character(&a.character_id)).cloned();
                    let kind = character.as_ref().map(|c| c.kind);
                    // What a character has is named the way its own theme names it.
                    let theme = character.map_or_else(|| self.catalog.id.clone(), |c| self.catalog_of(&c).id.clone());
                    let own = self.rebase(&entry.id, &theme);
                    if crate::panel::holdable(&entry) {
                        self.hold(&id, Some(&own));
                        self.selected = Selection::Actor(id);
                        return;
                    }
                    if crate::panel::wearable(&entry) && kind.is_some_and(|k| k != zapper_core::CharacterKind::Imported) {
                        self.wear(&id, Some(&own));
                        self.selected = Selection::Actor(id);
                        return;
                    }
                }
                self.add_prop(&entry);
            }
            TrayItem::Effect(entry) => self.add_effect(&entry),
            TrayItem::Sound(entry) => self.add_sound(&entry),
            TrayItem::OwnSound(path) => self.add_own_sound(&path),
            TrayItem::Bubble(kind) => self.add_bubble(kind),
        }
        let Some(at) = at else { return };
        // The middle of the picture goes to the pointer.
        let what = self.selected.clone();
        if let Some(c) = self.corners(&what, self.local_time()) {
            let middle = ((c[0].0 + c[2].0) * 0.5, (c[0].1 + c[2].1) * 0.5);
            edit::place(self.scene_mut(), &what, edit::End::Both, |p| {
                p.x += at.0 - middle.0;
                p.y += at.1 - middle.1;
            });
            self.mark_dirty();
        }
    }

    fn set_background(&mut self, entry: &AssetEntry) {
        let height = self.project.height;
        self.scene_mut().set_background(Some(background_of(entry)), height);
        self.mark_dirty();
        self.set_status(format!("Background: {}", entry.name));
    }

    pub(crate) fn add_character(&mut self, character: Character) {
        let layer = self.scene().next_layer();
        self.project.ensure_cast(character.clone());
        let mut actor = Actor::new(&character, layer);
        // They start in their own theme's standing.
        let catalog = self.catalog_of(&character);
        let rest = match character.kind {
            CharacterKind::Prebuilt => {
                let id = character.prebuilt_id.as_deref().unwrap_or_default();
                catalog.prebuilt(id).map(|p| p.default_action.clone())
            }
            _ => catalog.bodyshape(&character.bodyshape).map(|b| b.default_action.clone()),
        };
        if let Some(rest) = rest.filter(|r| !r.is_empty()) {
            actor.cues[0].action_id = rest;
        }
        let (w, h) = self.stage_size();
        (actor.x, actor.y) = (w * 0.5, h * 0.9);
        self.selected = Selection::Actor(actor.id.clone());
        self.panel_tab = PanelTab::Actions;
        self.action_search.clear();
        self.scene_mut().actors.push(actor);
        self.mark_dirty();
        self.set_status(format!("Added {}", character.name));
    }

    fn add_prop(&mut self, entry: &AssetEntry) {
        let layer = self.scene().next_layer();
        let mut prop = PropObject::new(entry.id.clone(), entry.name.clone(), layer);
        let (w, h) = self.stage_size();
        (prop.x, prop.y) = (w * 0.5, h * 0.6);
        self.selected = Selection::Prop(prop.id.clone());
        self.scene_mut().props.push(prop);
        self.mark_dirty();
        self.set_status(format!("Added {}", entry.name));
    }

    pub(crate) fn add_effect(&mut self, entry: &AssetEntry) {
        let scripted = ScriptedEffect::from_id(&entry.id);
        let mut effect = EffectObject {
            asset_id: entry.id.clone(),
            name: effect_name(entry).to_string(),
            layer: self.scene().next_layer() + 50,
            start: self.local_time(),
            duration: 2.0,
            ..blank_effect()
        };
        let length = self.scene().duration;
        match scripted {
            Some(ScriptedEffect::FadeIn) => (effect.start, effect.duration) = (0.0, length.min(1.0)),
            Some(ScriptedEffect::FadeOut) => {
                effect.duration = length.min(1.0);
                effect.start = length - effect.duration;
            }
            // The classic ones last for the whole scene.
            Some(_) => (effect.start, effect.duration) = (0.0, 0.0),
            // Weather, fire and the like go on; a bang is seen once, to its end.
            None if edit::carries_over(&entry.id) => effect.duration = 0.0,
            None => {
                // A plain colour or a short flicker has no end of its own.
                let seconds = self.renderer.effect_seconds(&entry.id).unwrap_or(2.0);
                let endless = seconds < 0.6 || entry.id.contains("_screen");
                effect.duration = if endless { 0.0 } else { seconds.min(10.0) };
            }
        }
        let end = effect.start + effect.duration;
        let id = effect.id.clone();
        self.selected = Selection::Effect(id.clone());
        self.scene_mut().effects.push(effect);
        // Centre the artwork. Its own origin is often a corner.
        let what = self.selected.clone();
        if let Some(c) = self.corners(&what, self.local_time()) {
            let (w, h) = self.stage_size();
            edit::place(self.scene_mut(), &what, edit::End::Both, |p| {
                p.x += (w - c[0].0 - c[2].0) * 0.5;
                p.y += (h - c[0].1 - c[2].1) * 0.5;
            });
        }
        self.mark_dirty();
        self.make_room(self.scene_index, end);
        self.set_status(match scripted {
            Some(s) => format!("Added {}. Press play to see it.", s.name()),
            None => format!("Added {}", entry.name),
        });
    }

    fn add_sound(&mut self, entry: &AssetEntry) {
        let seconds = entry
            .duration_ms
            .map(|d| d as f32 / 1000.0)
            .filter(|d| *d > 0.1)
            .unwrap_or(3.0);
        self.put_sound(SoundClip::new(entry.id.clone(), entry.name.clone(), seconds));
    }

    fn add_own_sound(&mut self, path: &Path) {
        match crate::voice::seconds_of(path) {
            Ok(seconds) => {
                let file = path.display().to_string();
                let name = crate::voice::file_title(path);
                let mut sound = SoundClip::new(file.clone(), name, seconds);
                sound.file = Some(file);
                self.put_sound(sound);
            }
            Err(e) => self.set_status(format!("That sound cannot be played: {e}")),
        }
    }

    fn put_sound(&mut self, mut sound: SoundClip) {
        sound.start = self.local_time();
        self.set_status(format!("Added {}", sound.name));
        self.selected = Selection::Sound(sound.id.clone());
        let end = self.belongs_to_scene(&sound).then_some(sound.start + sound.duration);
        self.scene_mut().sounds.push(sound);
        if let Some(end) = end {
            self.make_room(self.scene_index, end);
        }
    }

    pub(crate) fn add_bubble(&mut self, kind: BubbleKind) {
        let (width, height) = self.stage_size();
        let start = self.local_time();
        let mut bubble = Bubble {
            kind,
            start,
            // Bubbles stay for the rest of the scene, like in the classic editor.
            duration: (self.scene().duration - start).max(0.5),
            ..Default::default()
        };
        bubble.x = (width - bubble.w) * 0.5;
        if kind == BubbleKind::Caption {
            (bubble.w, bubble.h) = (width - 80.0, 52.0);
            (bubble.x, bubble.y) = (40.0, height - bubble.h - 16.0);
            bubble.font_size = 17.0;
        } else if matches!(self.selected, Selection::Actor(_)) {
            // Above the character that is selected.
            let what = self.selected.clone();
            if let Some(c) = self.corners(&what, start) {
                let top = c.iter().fold(f32::MAX, |m, p| m.min(p.1));
                let middle = (c[0].0 + c[2].0) * 0.5;
                bubble.x = (middle - bubble.w * 0.5).clamp(4.0, (width - bubble.w - 4.0).max(4.0));
                bubble.y = (top - bubble.h - bubble.tail_y).clamp(4.0, (height - bubble.h).max(4.0));
            }
        }
        self.selected = Selection::Bubble(bubble.id.clone());
        self.scene_mut().bubbles.push(bubble);
        self.mark_dirty();
        self.set_status(format!("Added {}", bubble_kind_name(kind)));
    }

    pub(crate) fn add_camera_move(&mut self, kind: CameraMove) {
        let stage = self.stage_size();
        let length = self.scene().duration;
        let shot = |time: f32, x: f32, zoom: f32| {
            let mut key = zapper_core::CameraKey { time, ..Default::default() };
            edit::frame_shot(&mut key, stage, (x, stage.1 * 0.5), stage.0 / zoom);
            key
        };
        let half = stage.0 * 0.5;
        let shots = match kind {
            CameraMove::Cut => vec![shot(0.0, half, 1.6)],
            CameraMove::Zoom => vec![shot(0.0, half, 1.0), shot(length.min(1.0), half, 1.6)],
            CameraMove::Pan => {
                let side = half / 1.6;
                vec![shot(0.0, side, 1.6), shot(length, stage.0 - side, 1.6)]
            }
        };
        self.selected = Selection::Camera(shots.len() - 1);
        edit::set_shots(&mut self.scene_mut().camera, shots);
        self.through_camera = false;
        self.mark_dirty();
        self.set_status("Drag the frame on the stage to choose what the camera films.");
    }

    pub(crate) fn delete_selected(&mut self) {
        let what = std::mem::replace(&mut self.selected, Selection::None);
        if let Selection::Sound(id) = &what {
            if let Some((s, n)) = edit::find_sound(&self.project, id) {
                self.project.scenes[s].sounds.remove(n);
            }
            return;
        }
        let scene = self.scene_mut();
        match &what {
            Selection::Actor(id) => scene.actors.retain(|a| a.id != *id),
            Selection::Prop(id) => scene.props.retain(|p| p.id != *id),
            Selection::Bubble(id) => scene.bubbles.retain(|b| b.id != *id),
            Selection::Effect(id) => scene.effects.retain(|e| e.id != *id),
            Selection::Camera(_) => scene.camera = Default::default(),
            Selection::Backdrop => scene.set_background(None, 0),
            Selection::BackdropPart(depth) => {
                if let Some(bg) = &mut scene.background {
                    bg.parts.entry(*depth).or_default().removed = true;
                }
            }
            // Scenes have their own delete, so a stray key never removes one.
            Selection::Scene => self.selected = what,
            Selection::Sound(_) | Selection::None => {}
        }
        self.mark_dirty();
    }

    pub(crate) fn copy(&mut self) {
        if matches!(self.selected, Selection::Backdrop | Selection::BackdropPart(_)) {
            self.set_status("Parts of the background cannot be copied.");
            return;
        }
        self.clipboard = edit::copy(&self.project, self.scene(), &self.selected);
        self.set_status(match &self.clipboard {
            Some(Copied::Scene(_)) => "Scene copied.",
            _ => "Copied.",
        });
    }

    pub(crate) fn paste(&mut self) {
        let Some(copied) = self.clipboard.clone() else {
            return;
        };
        if matches!(copied, Copied::Scene(_)) {
            self.insert_copied_scene(self.scene_index + 1);
            return;
        }
        let at = self.local_time();
        if let Some(what) = edit::paste(self.scene_mut(), &copied, at) {
            self.selected = what;
            self.mark_dirty();
        }
    }

    // -- Scenes ------------------------------------------------------------

    pub(crate) fn add_scene(&mut self, after: usize, kind: AddScene) {
        let last = &self.project.scenes[after.min(self.project.scenes.len() - 1)];
        let scene = match kind {
            AddScene::Continue => edit::continued(last, &self.project, &|c| self.catalog_of(c)),
            AddScene::Copy => edit::duplicate(last),
            AddScene::Blank => Scene {
                duration: NEW_SCENE,
                ..Default::default()
            },
        };
        self.insert_scene(after + 1, scene);
    }

    fn insert_scene(&mut self, at: usize, mut scene: Scene) {
        let at = at.min(self.project.scenes.len());
        if scene.name.is_empty() || scene.name.starts_with("Scene ") {
            scene.name = format!("Scene {}", self.project.scenes.len() + 1);
        }
        self.project.scenes.insert(at, scene);
        self.go_to_scene(at);
    }

    pub(crate) fn insert_copied_scene(&mut self, at: usize) {
        if let Some(Copied::Scene(scene)) = &self.clipboard {
            let scene = edit::duplicate(scene);
            self.insert_scene(at, scene);
        }
    }

    pub(crate) fn duplicate_scene(&mut self, i: usize) {
        self.add_scene(i, AddScene::Copy);
        self.selected = Selection::Scene;
    }

    pub(crate) fn move_scene(&mut self, from: usize, to: usize) {
        if from != to && from < self.project.scenes.len() && to < self.project.scenes.len() {
            let scene = self.project.scenes.remove(from);
            self.project.scenes.insert(to, scene);
            self.go_to_scene(to);
        }
    }

    pub(crate) fn delete_scene(&mut self, i: usize) {
        if self.project.scenes.len() > 1 {
            self.project.scenes.remove(i);
            self.go_to_scene(i.min(self.project.scenes.len() - 1));
            self.set_status("Scene deleted. Ctrl+Z brings it back.");
        }
    }

    pub(crate) fn clear_scene(&mut self, i: usize) {
        let scene = &mut self.project.scenes[i];
        *scene = Scene {
            id: scene.id.clone(),
            name: scene.name.clone(),
            duration: scene.duration,
            ..Default::default()
        };
        self.go_to_scene(i);
        self.set_status("Scene cleared. Ctrl+Z brings it back.");
    }

    // -- Characters --------------------------------------------------------

    pub(crate) fn new_character(&mut self) {
        self.creator = CreatorState::new(&self.shelf, &self.store);
        self.mode = Mode::Creator;
        self.playing = false;
    }

    pub(crate) fn edit_character(&mut self, character: Character) {
        if character.theme_id != self.shelf.id && self.store.theme_dir(&character.theme_id).is_dir() {
            self.show_theme(&character.theme_id);
        }
        self.new_character();
        self.creator.open(character, &self.shelf);
    }

    /// Put a character in the library, where every video can use it.
    pub(crate) fn keep_character(&mut self, character: &Character) {
        match self.library.save(character) {
            Ok(()) => self.set_status(format!("{} is in My characters now.", character.name)),
            Err(e) => self.set_status(format!("{} could not be saved: {e}", character.name)),
        }
    }

    /// Save what is in the Character Creator for every video. A character this
    /// video already uses changes here as well.
    pub(crate) fn save_creation(&mut self, add_to_video: bool) -> bool {
        let character = &mut self.creator.character;
        if character.name.trim().is_empty() {
            character.name = "New Character".into();
        }
        let character = character.clone();
        if let Err(e) = self.library.save(&character) {
            self.set_status(format!("{} could not be saved: {e}", character.name));
            return false;
        }
        if self.project.character(&character.id).is_some() {
            self.project.ensure_cast(character.clone());
            for scene in &mut self.project.scenes {
                let same = |a: &&mut Actor| a.character_id == character.id;
                scene.actors.iter_mut().filter(same).for_each(|a| a.name = character.name.clone());
            }
            self.mark_dirty();
        }
        if add_to_video {
            self.mode = Mode::Maker;
            self.add_character(character.clone());
        }
        self.set_status(format!("{} is saved in My characters, for every video.", character.name));
        true
    }

    // -- Preview window ----------------------------------------------------

    pub(crate) fn open_preview(&mut self, from: f32) {
        self.audition.stop();
        self.preview_open = true;
        self.seek_movie(from);
        self.playing = true;
    }

    pub(crate) fn close_preview(&mut self) {
        self.preview_open = false;
        self.playing = false;
        self.seek(self.project.scene_start(self.scene_index));
    }

    /// Move the playhead and open the scene it lands in.
    pub(crate) fn seek_movie(&mut self, time: f32) {
        let time = time.clamp(0.0, (self.duration() - 0.02).max(0.0));
        self.scene_index = self.project.scene_at(time).map_or(0, |(i, _)| i);
        self.seek(time);
    }

    pub(crate) fn show_import(&mut self) {
        self.import_ui.show(self.prefs.import_dir.as_deref());
    }

    // -- Playback / render -------------------------------------------------

    fn advance(&mut self, ctx: &egui::Context) {
        for problem in self.soundtrack.poll() {
            self.set_status(problem);
        }
        if self.playing {
            self.advance_playback(ctx);
        } else if self.play_clock.take().is_some() {
            self.soundtrack.stop();
        }
        let wanted = self.tryout_next.take().filter(|_| !self.playing);
        match (&self.tryout, wanted) {
            (None, None) => {}
            (Some((id, action, _)), Some(next)) if (id, action) == (&next.0, &next.1) => {
                self.stage_dirty = true;
                ctx.request_repaint_after(Duration::from_millis(42));
            }
            (_, next) => {
                self.tryout = next.map(|(id, action)| (id, action, Instant::now()));
                self.stage_dirty = true;
                ctx.request_repaint();
            }
        }
        self.run_backdrop(ctx);
        // The movie runs at 24 fps, so there is nothing new to draw in between.
        let frame = (self.time * 24.0 + 0.001).floor() as i64;
        if (self.stage_dirty || frame != self.rendered_frame) && self.mode == Mode::Maker {
            let idle = if self.playing || self.preview_open { 0.0 } else { self.idle.1 };
            self.renderer.set_idle(idle);
            self.sync_stage(ctx);
            self.stage_dirty = false;
            self.rendered_frame = frame;
        }
    }

    /// Flags wave and lights blink while the scene is being edited.
    fn run_backdrop(&mut self, ctx: &egui::Context) {
        const STEP: f32 = 1.0 / 12.0;
        let still = self.playing || self.preview_open || self.mode != Mode::Maker;
        if still || !self.prefs.live_backdrops {
            if self.idle.1 != 0.0 {
                self.idle.1 = 0.0;
                self.stage_dirty = true;
            }
            return;
        }
        // Nobody is watching a window in the back, or one left alone.
        if ctx.input(|i| !i.events.is_empty()) {
            self.touched = Instant::now();
        }
        if !ctx.input(|i| i.focused) || self.touched.elapsed() > Duration::from_secs(60) {
            return;
        }
        let scene = &self.project.scenes[self.scene_index];
        if !self.renderer.backdrop_moves(scene) {
            return;
        }
        let since = self.idle.0.elapsed().as_secs_f32();
        if since >= STEP * 0.95 {
            // After a pause it goes on where it was.
            self.idle = (Instant::now(), self.idle.1 + since.min(STEP * 2.0));
            self.stage_dirty = true;
        }
        ctx.request_repaint_after(Duration::from_secs_f32(STEP));
    }

    fn advance_playback(&mut self, ctx: &egui::Context) {
        let (started, from) = match self.play_clock {
            Some(clock) => clock,
            None => {
                // Mouths follow the voices even without sound.
                self.prepare_soundtrack();
                if !self.prefs.muted {
                    if self.soundtrack.is_mixing() {
                        // Picture and sound start together.
                        ctx.request_repaint_after(Duration::from_millis(15));
                        return;
                    }
                    if let Err(e) = self.soundtrack.play(self.time) {
                        self.set_status(format!("Playing without sound: {e}"));
                    }
                }
                let clock = (Instant::now(), self.time);
                self.play_clock = Some(clock);
                clock
            }
        };
        // Follow the real clock, so slow frames never drift from the sound.
        self.time = from + started.elapsed().as_secs_f32();
        if self.time >= self.duration() {
            self.seek(0.0);
            if self.preview_open {
                // The player stops at the end; the stage starts over.
                self.playing = false;
            }
        }
        if let Some((index, _)) = self.project.scene_at(self.time) {
            if index != self.scene_index {
                self.scene_index = index;
                self.selected = Selection::None;
            }
        }
        ctx.request_repaint_after(Duration::from_millis(12));
    }

    // -- Persistence -------------------------------------------------------

    /// Save to the project's own file. Returns whether it worked.
    pub(crate) fn save_project(&mut self) -> bool {
        let path = self.project_path.clone().unwrap_or_else(|| {
            // Never write over a different project that has the same title.
            let name = slug(&self.project.title);
            let dir = projects_dir();
            (1..)
                .map(|n| match n {
                    1 => dir.join(format!("{name}.zapper.json")),
                    n => dir.join(format!("{name}-{n}.zapper.json")),
                })
                .find(|p| !p.exists())
                .expect("an unused file name exists")
        });
        self.project.modified_at = zapper_core::now_string();
        let result = serde_json::to_vec_pretty(&self.project)
            .map_err(anyhow::Error::from)
            .and_then(|json| write_atomic(&path, &json));
        match result {
            Ok(()) => {
                self.set_status(format!("Saved {}", path.display()));
                self.project_path = Some(path);
                self.history.mark_saved(&self.project);
                true
            }
            Err(e) => {
                self.set_status(format!("Save failed: {e}"));
                false
            }
        }
    }

    fn load_project(&mut self, path: &Path) {
        let result = std::fs::read_to_string(path)
            .map_err(anyhow::Error::from)
            .and_then(|s| serde_json::from_str::<Project>(&s).map_err(anyhow::Error::from))
            .and_then(|p| Ok((self.catalogs.get(&p.theme_id)?, p)));
        match result {
            Ok((catalog, mut project)) => {
                project.upgrade();
                let missing = project
                    .assets_root
                    .as_ref()
                    .is_some_and(|root| !Path::new(root).is_dir());
                self.activate(project, catalog, Some(path.to_path_buf()));
                self.show_open = false;
                self.set_status(if missing {
                    "Opened, but the files imported with this movie are missing.".to_string()
                } else {
                    format!("Opened {}", path.display())
                });
            }
            Err(e) => self.set_status(format!("Open failed: {e}")),
        }
    }

    // -- Export ------------------------------------------------------------

    /// Pick an export size with the movie's own shape.
    pub(crate) fn set_export_height(&mut self, height: u32) {
        let (w, h) = self.stage_size();
        self.export_ui.height = height;
        // H.264 needs even dimensions.
        self.export_ui.width = ((height as f32 * w / h / 2.0).round() as u32) * 2;
    }

    pub(crate) fn start_export(&mut self) {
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
        let store = self.project_store();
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
                .map(|notes| match notes.len() {
                    0 => path.display().to_string(),
                    n => format!("{} ({n} sound problems: {})", path.display(), notes.join("; ")),
                })
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(ExportMessage::Done(result));
        });
    }

    fn poll_export(&mut self, ctx: &egui::Context) {
        let mut messages = Vec::new();
        if let Some(rx) = &self.export_ui.rx {
            loop {
                match rx.try_recv() {
                    Ok(m) => messages.push(m),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if !messages.iter().any(|m| matches!(m, ExportMessage::Done(_))) {
                            messages.push(ExportMessage::Done(Err(
                                "The export stopped unexpectedly.".into(),
                            )));
                        }
                        break;
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(100));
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






    /// Accept movies and projects dropped onto the window.
    fn dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(path) = dropped {
            let is_json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
            if let Some(character) = crate::library::read(&path) {
                self.keep_character(&character);
            } else if is_json {
                self.request(Pending::Open(path), ctx);
            } else {
                self.request(Pending::Import(path), ctx);
            }
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop_hint"),
            ));
            painter.rect_filled(screen, 0.0, Color32::from_black_alpha(180));
            painter.text(
                screen.center(),
                Align2::CENTER_CENTER,
                "Drop to open it in Zapper",
                FontId::proportional(24.0),
                Color32::WHITE,
            );
        }
    }

    /// Record an undo step once an edit is finished, not for every pixel of a
    /// drag or every letter typed.
    fn record_history(&mut self, ctx: &egui::Context) {
        let finished = ctx.input(|i| {
            let key = i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: false, .. }));
            !i.pointer.any_down() && (i.pointer.any_released() || key)
        });
        if finished && !ctx.wants_keyboard_input() {
            self.history.commit(&self.project);
        }
    }
}

impl eframe::App for ZapperApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Seen for a moment at startup and while resizing: keep it dark.
        BG.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

impl ZapperApp {
    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::default()
                    .fill(NAVY)
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ctx, |ui| {
                // Old news fades away.
                let age = (self.status_at.elapsed().as_secs_f32() - 8.0).max(0.0) / 2.0;
                if age < 1.0 {
                    ctx.request_repaint_after(Duration::from_millis(500));
                }
                let color = MUTED.gamma_multiply((1.0 - age).clamp(0.0, 1.0));
                ui.label(RichText::new(&self.status).color(color).size(12.0));
            });
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut as Keys, Modifiers};
        // A question is on screen; answer that first.
        if self.pending.is_some() || self.forget.is_some() {
            return;
        }
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&Keys::new(m, k)));
        if pressed(Modifiers::COMMAND, Key::S) {
            self.save_project();
        }
        if pressed(Modifiers::COMMAND, Key::O) {
            self.show_open = true;
        }
        if pressed(Modifiers::COMMAND, Key::I) {
            self.show_import();
        }
        // While typing, the remaining keys belong to the text field.
        if ctx.wants_keyboard_input() {
            return;
        }
        if self.preview_open {
            if pressed(Modifiers::NONE, Key::Space) {
                self.playing = !self.playing;
            }
            if pressed(Modifiers::NONE, Key::Escape) {
                self.close_preview();
            }
            return;
        }
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            || pressed(Modifiers::COMMAND, Key::Y)
        {
            match self.mode {
                Mode::Creator => self.creator.step(true),
                Mode::Maker => self.undo_redo(true),
            }
        } else if pressed(Modifiers::COMMAND, Key::Z) {
            match self.mode {
                Mode::Creator => self.creator.step(false),
                Mode::Maker => self.undo_redo(false),
            }
        }
        if self.mode != Mode::Maker {
            return;
        }
        if pressed(Modifiers::NONE, Key::Space) {
            self.playing = !self.playing;
            self.mark_dirty();
        }
        if pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace) {
            self.delete_selected();
        }
        if pressed(Modifiers::NONE, Key::K) {
            self.add_key_here();
        }
        if pressed(Modifiers::NONE, Key::L) {
            self.toggle_layers();
        }
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        // The window system turns Ctrl+C, X and V into these.
        let (copy, cut, paste) = ctx.input(|i| {
            let has = |f: fn(&egui::Event) -> bool| i.events.iter().any(f);
            (
                has(|e| matches!(e, egui::Event::Copy)),
                has(|e| matches!(e, egui::Event::Cut)),
                has(|e| matches!(e, egui::Event::Paste(_))),
            )
        });
        if copy || cut {
            self.copy();
            ctx.copy_text(CLIP_TEXT.into());
            let scene = matches!(self.clipboard, Some(Copied::Scene(_)));
            if cut && !scene {
                self.delete_selected();
            }
        }
        if paste {
            self.paste();
        }
        if self.selected == Selection::None {
            return;
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            self.selected = Selection::None;
            return;
        }
        let (nudge, step) = ctx.input(|i| {
            let axis = |neg, pos| i.key_pressed(pos) as i32 as f32 - i.key_pressed(neg) as i32 as f32;
            (
                Vec2::new(
                    axis(Key::ArrowLeft, Key::ArrowRight),
                    axis(Key::ArrowUp, Key::ArrowDown),
                ),
                if i.modifiers.shift { 10.0 } else { 1.0 },
            )
        });
        if nudge != Vec2::ZERO && !self.playing {
            if edit::is_locked(self.scene(), &self.selected) {
                self.set_status("This is locked. Unlock it in the Layers window to move it.");
            } else {
                self.move_selected(nudge * step);
            }
        }
    }

    /// One pass of the whole editor.
    pub(crate) fn frame(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.history.is_unsaved(&self.project)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }
        self.poll_export(ctx);
        self.thumbs.poll(ctx);
        if let Some(movie) = self.import_ui.poll() {
            self.finish_import(movie);
        }
        if self.import_ui.is_running() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.voice.is_recording() && !matches!(self.selected, Selection::Actor(_)) {
            // Nobody to speak for any more. The recording stays in the library.
            self.voice.stop_recording();
            self.set_status("Recording stopped. It is in Your library.");
        }
        self.dropped_files(ctx);
        self.keyboard(ctx);
        self.advance(ctx);
        self.top_bar(ctx);
        self.status_bar(ctx);
        if self.mode == Mode::Maker {
            egui::TopBottomPanel::bottom("timeline_panel")
                .resizable(true)
                .default_height(crate::timeline::PANEL_HEIGHT)
                .height_range(130.0..=460.0)
                .frame(egui::Frame::default().fill(theme::PANEL))
                .show(ctx, |ui| self.timeline_ui(ui));
            egui::SidePanel::left("asset_tray")
                .resizable(true)
                .default_width(390.0)
                .width_range(330.0..=560.0)
                .frame(egui::Frame::default().fill(theme::PANEL))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if self.selected == Selection::None {
                        self.tray_ui(ui);
                    } else {
                        self.settings_ui(ui);
                    }
                });
            self.stage_panel(ctx);
            self.carry(ctx);
            self.layers_window(ctx);
        } else {
            self.creator_ui(ctx);
        }
        self.modals(ctx);
        self.voice_windows(ctx);
        self.font_windows(ctx);
        self.record_history(ctx);
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub(crate) fn new_project(catalog: &ThemeCatalog) -> Project {
    let mut project = Project {
        theme_id: catalog.id.clone(),
        title: "Untitled video".into(),
        ..Default::default()
    };
    let mut scene = Scene {
        name: "Scene 1".into(),
        // Like the original Studio: a new video starts with 60 frames.
        duration: crate::edit::NEW_SCENE,
        ..Default::default()
    };
    // A theme usually marks one of its furnished backgrounds as the default.
    let bg_entry = catalog
        .composites
        .iter()
        .chain(&catalog.backgrounds)
        .find(|b| b.is_default)
        .or_else(|| catalog.backgrounds.first());
    if let Some(ch) = default_character(catalog) {
        project.ensure_cast(ch.clone());
        let mut actor = Actor::new(&ch, 1);
        (actor.x, actor.y) = (275.0, 325.0);
        scene.actors.push(actor);
    }
    scene.set_background(bg_entry.map(background_of), project.height);
    project.scenes = vec![scene];
    project
}

/// A theme as the tray of a video of another theme shows it: its own
/// backgrounds, props, sounds and effects named `theme.file`, and those it
/// shares from `common` named `common.file`, so the video finds them.
/// Characters keep their theme in themselves. At home nothing changes.
pub(crate) fn shelf_view(store: &AssetStore, catalog: &ThemeCatalog, home: &str) -> ThemeCatalog {
    let mut view = catalog.clone();
    if catalog.id == home {
        return view;
    }
    let common = store.theme_dir("common");
    let theme = catalog.id.clone();
    let name = |e: &mut AssetEntry, kind: AssetKind| {
        let found = (!e.file.is_empty()).then(|| store.resolve_theme_asset(&theme, kind, &e.file)).flatten();
        let from = if found.is_some_and(|p| p.starts_with(&common)) { "common" } else { theme.as_str() };
        e.id = format!("{from}.{}", e.id);
        if !e.file.is_empty() {
            e.file = format!("{from}.{}", e.file);
        }
    };
    for e in view.backgrounds.iter_mut() {
        name(e, AssetKind::Background);
    }
    for e in view.composites.iter_mut() {
        e.id = format!("{theme}.{}", e.id);
    }
    for e in view.props.iter_mut() {
        name(e, AssetKind::Prop);
    }
    for e in view.sounds.iter_mut() {
        name(e, AssetKind::Sound);
    }
    // Scripted effects are code, the same in every theme.
    for e in view.effects.iter_mut().filter(|e| ScriptedEffect::from_id(&e.id).is_none()) {
        name(e, AssetKind::Effect);
    }
    view
}

fn background_of(entry: &AssetEntry) -> SceneBackground {
    SceneBackground {
        color: Some("#DCE6F0".into()),
        ..SceneBackground::from_entry(entry)
    }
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

pub(crate) fn projects_dir() -> PathBuf {
    AssetStore::app_data_dir().join("projects")
}

fn default_export_path() -> String {
    let dir = AssetStore::app_data_dir().join("exports");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("zapper-video.mp4").display().to_string()
}

pub(crate) fn slug(name: &str) -> String {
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

pub(crate) fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub(crate) fn bubble_kind_name(kind: BubbleKind) -> &'static str {
    match kind {
        BubbleKind::Speech => "Speech",
        BubbleKind::Thought => "Thought",
        BubbleKind::Shout => "Shout",
        BubbleKind::Caption => "Caption",
        BubbleKind::Sign => "Sign",
        BubbleKind::Blank => "Blank",
    }
}

pub(crate) fn fit_size(avail: Vec2, aspect: f32) -> Vec2 {
    let width = avail.x.min(avail.y * aspect).max(80.0);
    Vec2::new(width, width / aspect)
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
