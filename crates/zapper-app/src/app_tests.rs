//! Drives the whole editor with simulated input. These tests do nothing when no
//! classic asset store is installed.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};
use zapper_core::AssetKind;

struct Editor {
    ctx: egui::Context,
    app: ZapperApp,
    clock: f64,
}

impl Editor {
    fn new() -> Option<Self> {
        AssetStore::require_default().ok()?;
        // Never touch the real projects and settings.
        static DATA: std::sync::Once = std::sync::Once::new();
        DATA.call_once(|| {
            let dir = std::env::temp_dir().join(format!("zapper-tests-{}", std::process::id()));
            std::env::set_var("XDG_DATA_HOME", dir.join("data"));
            std::env::set_var("XDG_CACHE_HOME", dir.join("cache"));
        });
        let ctx = egui::Context::default();
        let app = ZapperApp::with_context(&ctx);
        let mut editor = Self {
            ctx,
            app,
            clock: 0.0,
        };
        editor.app.prefs.muted = true;
        // Layout settles after a couple of passes.
        (0..3).for_each(|_| editor.step(vec![]));
        Some(editor)
    }

    fn input(&mut self, events: Vec<Event>) -> RawInput {
        self.clock += 0.1;
        let modifiers = events
            .iter()
            .find_map(|e| match e {
                Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
            time: Some(self.clock),
            modifiers,
            events,
            ..Default::default()
        }
    }

    fn step(&mut self, events: Vec<Event>) {
        let input = self.input(events);
        self.run(input);
    }

    fn run(&mut self, input: RawInput) {
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| app.frame(ctx));
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.step(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn drag(&mut self, from: Pos2, by: Vec2) {
        self.step(vec![Event::PointerMoved(from)]);
        self.step(vec![Self::button(from, true)]);
        for i in 1..=10 {
            self.step(vec![Event::PointerMoved(from + by * (i as f32 / 10.0))]);
        }
        self.step(vec![Self::button(from + by, false)]);
        self.step(vec![]);
    }

    fn click(&mut self, at: Pos2) {
        self.step(vec![Event::PointerMoved(at)]);
        self.step(vec![Self::button(at, true)]);
        self.step(vec![Self::button(at, false)]);
        self.step(vec![]);
    }

    /// The middle of a piece of text on the screen.
    fn find_text(&mut self, text: &str) -> Option<Pos2> {
        fn look(shape: &egui::Shape, text: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Vec(all) => all.iter().find_map(|s| look(s, text)),
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
                _ => None,
            }
        }
        let input = self.input(vec![]);
        let app = &mut self.app;
        let shown = self.ctx.run(input, |ctx| app.frame(ctx));
        shown.shapes.iter().rev().find_map(|s| look(&s.shape, text))
    }

    /// The middle of every piece of text that says exactly this.
    fn find_all_text(&mut self, text: &str) -> Vec<Pos2> {
        fn look(shape: &egui::Shape, text: &str, out: &mut Vec<Pos2>) {
            match shape {
                egui::Shape::Vec(all) => all.iter().for_each(|s| look(s, text, out)),
                egui::Shape::Text(t) if t.galley.text() == text => out.push(t.visual_bounding_rect().center()),
                _ => {}
            }
        }
        let input = self.input(vec![]);
        let app = &mut self.app;
        let shown = self.ctx.run(input, |ctx| app.frame(ctx));
        let mut out = Vec::new();
        shown.shapes.iter().for_each(|s| look(&s.shape, text, &mut out));
        out
    }

    /// Put the first character of the theme into the scene.
    fn put_character(&mut self) -> Option<String> {
        let catalog = self.app.catalog.clone();
        let shape = catalog.bodyshapes.first()?;
        let character = zapper_core::Character::from_bodyshape(&catalog, shape, "test", "Test");
        let mut actor = zapper_core::Actor::new(&character, 50);
        (actor.x, actor.y) = (200.0, 300.0);
        let id = actor.id.clone();
        self.app.project.ensure_cast(character);
        self.app.scene_mut().actors.push(actor);
        self.app.mark_dirty();
        self.step(vec![]);
        Some(id)
    }

    fn stage(&self) -> Rect {
        self.app.view.screen
    }

    /// Screen position and scale of a point in stage units.
    fn on_stage(&self, x: f32, y: f32) -> (Pos2, f32) {
        let rect = self.stage();
        let scale = rect.width() / self.app.stage_size().0;
        (rect.min + Vec2::new(x, y) * scale, scale)
    }

    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&ZapperApp) -> bool) {
        for _ in 0..1000 {
            self.step(vec![]);
            if done(&self.app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for {what}: {}", self.app.status);
    }

    fn drop_file(&mut self, path: &Path) {
        let mut input = self.input(vec![]);
        input.dropped_files.push(egui::DroppedFile {
            path: Some(path.to_path_buf()),
            ..Default::default()
        });
        self.run(input);
    }
}

fn movie(name: &str) -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../VIDEO-TEST-FILE-ARCHIVED")
        .join(name);
    path.is_file().then_some(path)
}

#[test]
fn dragging_follows_the_pointer_both_ways_and_undoes() {
    let Some(mut e) = Editor::new() else { return };
    let before = e.app.scene().actors[0].clone();
    let (pos, scale) = e.on_stage(before.x, before.y - 40.0);
    e.drag(pos, Vec2::new(60.0, -80.0) * scale);
    let after = e.app.scene().actors[0].clone();
    assert_eq!(e.app.selected, Selection::Actor(before.id.clone()));
    assert!((after.x - before.x - 60.0).abs() < 1.0, "x moved {}", after.x - before.x);
    assert!((after.y - before.y + 80.0).abs() < 1.0, "y moved {}", after.y - before.y);

    e.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(e.app.scene().actors[0].x, before.x, "{}", e.app.status);
    e.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(e.app.scene().actors[0].x, after.x);
}

#[test]
fn delete_key_removes_the_selection_and_undo_restores_it() {
    let Some(mut e) = Editor::new() else { return };
    let a = e.app.scene().actors[0].clone();
    let (pos, _) = e.on_stage(a.x, a.y - 40.0);
    e.click(pos);
    e.key(Key::Delete, Modifiers::NONE);
    assert!(e.app.scene().actors.is_empty());
    e.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(e.app.scene().actors.len(), 1);
}

#[test]
fn dropping_a_classic_movie_opens_it() {
    let (Some(mut e), Some(path)) = (Editor::new(), movie("VIDEO2.zip")) else {
        return;
    };
    e.drop_file(&path);
    e.wait_for("the import", |a| a.project.scenes.len() == 5);
    let (w, h) = e.app.stage_size();
    assert_eq!((w, h), (550.0, 310.0));
    let stage = e.stage();
    assert!((stage.width() / stage.height() - w / h).abs() < 0.01);
    assert!(e.app.import_notes.is_empty(), "{:?}", e.app.import_notes);

    // Every scene can be reached, and new objects start at its playhead.
    e.app.go_to_scene(3);
    e.step(vec![]);
    assert!(e.app.local_time() < 0.001);
    assert!((e.app.time - 13.75).abs() < 0.001);

    // Characters can be grabbed where they are drawn.
    e.app.go_to_scene(2);
    e.step(vec![]);
    let actor = e.app.scene().actors[0].clone();
    let who = Selection::Actor(actor.id.clone());
    let c = e.app.corners(&who, 0.0).unwrap();
    let (pos, _) = e.on_stage((c[0].0 + c[2].0) * 0.5, c[0].1 + (c[2].1 - c[0].1) * 0.3);
    e.click(pos);
    assert_eq!(e.app.selected, Selection::Actor(actor.id));

    // Saving and opening again keeps the movie's bundled files.
    e.key(Key::S, Modifiers::COMMAND);
    let saved = e.app.project_path.clone().expect("the project was saved");
    e.app.run_pending(Pending::New, &e.ctx.clone());
    assert_eq!(e.app.project.scenes.len(), 1);
    e.drop_file(&saved);
    assert_eq!(e.app.project.scenes.len(), 5, "{}", e.app.status);
    let root = e.app.project.assets_root.clone().unwrap();
    assert!(Path::new(&root).is_dir());
    assert_eq!(e.app.project_store().extra_roots(), [PathBuf::from(root)]);
}

#[test]
fn a_bad_file_is_explained_and_changes_nothing() {
    let Some(mut e) = Editor::new() else { return };
    let path = std::env::temp_dir().join(format!("zapper-not-a-movie-{}.zip", std::process::id()));
    std::fs::write(&path, b"this is not a zip").unwrap();
    let before = e.app.project.id.clone();
    e.drop_file(&path);
    e.wait_for("the error", |a| a.import_ui.error.is_some());
    let _ = std::fs::remove_file(&path);
    assert_eq!(e.app.project.id, before);
}

#[test]
fn unsaved_work_is_never_thrown_away_silently() {
    let (Some(mut e), Some(path)) = (Editor::new(), movie("VIDEO1.zip")) else {
        return;
    };
    e.app.project.title = "Precious".into();
    e.drop_file(&path);
    assert!(matches!(e.app.pending, Some(Pending::Import(_))));
    (0..20).for_each(|_| e.step(vec![]));
    assert_eq!(e.app.project.title, "Precious");
    assert!(!e.app.import_ui.is_running());
}

#[test]
fn same_title_does_not_overwrite_another_project() {
    let Some(mut e) = Editor::new() else { return };
    e.app.project.title = "Same name".into();
    assert!(e.app.save_project());
    let first = e.app.project_path.clone().unwrap();
    e.app.run_pending(Pending::New, &e.ctx.clone());
    e.app.project.title = "Same name".into();
    assert!(e.app.save_project());
    let second = e.app.project_path.clone().unwrap();
    assert_ne!(first, second);
    // Saving again reuses the project's own file.
    assert!(e.app.save_project());
    assert_eq!(e.app.project_path, Some(second));
}

#[test]
fn playback_keeps_real_time_and_follows_scenes() {
    let Some(mut e) = Editor::new() else { return };
    e.app.project.scenes[0].duration = 0.2;
    e.app.project.scenes.push(Scene::default());
    e.key(Key::Space, Modifiers::NONE);
    assert!(e.app.playing);
    let started = Instant::now();
    let from = e.app.time;
    std::thread::sleep(Duration::from_millis(400));
    e.step(vec![]);
    let lag = started.elapsed().as_secs_f32() - (e.app.time - from);
    assert!(lag.abs() < 0.15, "off by {lag}s");
    assert_eq!(e.app.scene_index, 1);
    e.key(Key::Space, Modifiers::NONE);
    assert!(!e.app.playing);
}

#[test]
fn timeline_bars_can_be_dragged() {
    let Some(mut e) = Editor::new() else { return };
    e.app.add_bubble(BubbleKind::Speech);
    let id = e.app.scene().bubbles[0].id.clone();
    (0..3).for_each(|_| e.step(vec![]));
    let bar = e
        .ctx
        .read_response(crate::timeline::object_bar_id(&Selection::Bubble(id)))
        .expect("the bubble has a bar")
        .rect;
    e.drag(bar.center(), Vec2::new(78.0, 0.0));
    let start = e.app.scene().bubbles[0].start;
    assert!((start - 1.0).abs() < 0.1, "start is {start}");
}

#[test]
fn a_bubble_can_have_another_font() {
    use zapper_assets::fonts::{families, Home};
    let Some(mut e) = Editor::new() else { return };
    e.app.add_bubble(BubbleKind::Speech);
    let mut ids = vec!["classic:No such font".to_string()];
    ids.extend(families(&e.app.store, Home::Classic).iter().map(|f| Home::Classic.id(&f.name)));
    for id in ids.iter().take(8) {
        e.app.scene_mut().bubbles[0].font = id.clone();
        e.app.mark_dirty();
        (0..2).for_each(|_| e.step(vec![]));
        // Showing it is not changing it.
        assert_eq!(e.app.scene().bubbles[0].font, *id);
    }
}

#[test]
fn showing_an_object_does_not_change_it() {
    let Some(mut e) = Editor::new() else { return };
    // Imported movies go beyond what the sliders offer.
    let actor = &mut e.app.project.scenes[0].actors[0];
    actor.scale = 4.5;
    let id = actor.id.clone();
    e.app.project.scenes[0].duration = 0.25;
    e.app.history.reset(&e.app.project);
    e.step(vec![]);
    e.app.selected = Selection::Actor(id);
    (0..3).for_each(|_| e.step(vec![]));
    assert!(!e.app.history.is_unsaved(&e.app.project));
}

#[test]
fn every_tray_tab_and_window_draws() {
    let Some(mut e) = Editor::new() else { return };
    for tab in [
        TrayTab::Characters,
        TrayTab::Backgrounds,
        TrayTab::Props,
        TrayTab::Sounds,
        TrayTab::Effects,
        TrayTab::Text,
    ] {
        e.app.tray = tab;
        (0..3).for_each(|_| e.step(vec![]));
    }
    e.app.tray = TrayTab::Props;
    e.wait_for("thumbnails", |a| a.thumbs.loaded() > 5);
    e.app.show_settings = true;
    e.app.show_help = true;
    e.app.show_export = true;
    e.app.show_open = true;
    e.app.prefs.show_layers = true;
    e.key(Key::I, Modifiers::COMMAND);
    assert!(e.app.import_ui.open);
    e.app.mode = Mode::Creator;
    (0..3).for_each(|_| e.step(vec![]));
}

#[test]
fn a_new_video_opens_on_the_themes_own_default_background() {
    let Some(e) = Editor::new() else { return };
    let bg = e.app.scene().background.clone().unwrap();
    assert_eq!(bg.name, "Bedroom");
}

/// Every part gets its own picture, drawn without holding up the window.
#[test]
fn creator_part_pictures_load_in_the_background() {
    let Some(mut e) = Editor::new() else { return };
    e.app.mode = Mode::Creator;
    e.app.creator.sync(&e.app.catalog.clone());
    e.app.creator.category = "hair".into();
    let slowest = (0..5)
        .map(|_| {
            let t = Instant::now();
            e.step(vec![]);
            t.elapsed()
        })
        .max()
        .unwrap();
    assert!(slowest < Duration::from_millis(300), "a frame took {slowest:?}");
    e.wait_for("part pictures", |a| a.creator.thumbs.len() > 3);
}

#[test]
fn full_screen_effects_cover_the_stage() {
    let Some(mut e) = Editor::new() else { return };
    let entry = |e: &Editor, id: &str| {
        let found = e.app.catalog.effects.iter().find(|x| x.id == id);
        found.unwrap().clone()
    };
    let snow = entry(&e, "snow.swf");
    e.app.add_effect(&snow);
    e.step(vec![]);
    let what = e.app.selected.clone();
    let r = e.app.corners(&what, 0.0).expect("the effect has artwork");
    let r = Rect::from_points(&r.map(|(x, y)| Pos2::new(x, y)));
    let c = r.center();
    assert!((c.x - 275.0).abs() < 2.0 && (c.y - 180.0).abs() < 2.0, "{r:?}");
    // An earthquake has no artwork; it shakes the whole scene from start to end.
    let quake = entry(&e, "earthquake");
    assert!(!e.app.has_artwork(&quake, AssetKind::Effect));
    e.app.add_effect(&quake);
    let what = e.app.selected.clone();
    assert!(e.app.corners(&what, 0.0).is_none());
    let added = e.app.scene().effects.last().unwrap();
    assert_eq!((added.start, added.duration), (0.0, 0.0));
    assert_eq!(added.scripted(), Some(ScriptedEffect::Earthquake));
    assert!(e.app.has_artwork(&snow, AssetKind::Effect));
}

/// A character made once is there in every other video.
#[test]
fn created_characters_are_shared_between_videos() {
    let Some(mut e) = Editor::new() else { return };
    e.app.new_character();
    e.app.creator.character.name = "Everybody's friend".into();
    let id = e.app.creator.character.id.clone();
    assert!(e.app.save_creation(false));
    assert!(e.app.project.character(&id).is_none(), "only saved, not used yet");

    e.app.run_pending(Pending::New, &e.ctx.clone());
    assert!(e.app.library.get(&id).is_some());
    let friend = e.app.library.get(&id).unwrap().clone();
    e.app.add_item(TrayItem::Character(Box::new(friend.clone())), None);
    assert!(e.app.project.character(&id).is_some());

    // Changing it later changes it in this video too, not a copy of it.
    e.app.edit_character(friend);
    e.app.creator.character.name = "Best friend".into();
    assert!(e.app.save_creation(false));
    assert_eq!(e.app.project.character(&id).unwrap().name, "Best friend");
    assert_eq!(e.app.scene().actors.last().unwrap().name, "Best friend");
    assert_eq!(CharacterLibrary::load().get(&id).unwrap().name, "Best friend");
    e.app.mode = Mode::Maker;
    e.app.selected = Selection::None;
    e.app.tray = TrayTab::Characters;
    (0..3).for_each(|_| e.step(vec![]));
}

#[test]
fn a_movement_is_aimed_by_dragging_its_faded_copy() {
    let Some(mut e) = Editor::new() else { return };
    let who = Selection::Actor(e.app.scene().actors[0].id.clone());
    e.app.selected = who.clone();
    edit::add_movement(e.app.scene_mut(), &who, 550.0);
    e.app.mark_dirty();
    (0..3).for_each(|_| e.step(vec![]));
    let keys = |e: &Editor| edit::motion(e.app.scene(), &who).unwrap().keys.clone();
    let before = keys(&e);
    let end = before[1].t;
    let c = e.app.corners(&who, end).unwrap();
    let (pos, scale) = e.on_stage((c[0].0 + c[2].0) * 0.5, (c[0].1 + c[2].1) * 0.5);
    e.drag(pos, Vec2::new(-30.0, -50.0) * scale);
    let after = keys(&e);
    assert_eq!(e.app.selected, who);
    assert!((after[1].x - before[1].x + 30.0).abs() < 1.0, "{after:?}");
    assert!((after[1].y - before[1].y + 50.0).abs() < 1.0, "{after:?}");
    assert_eq!((after[0].x, after[0].y), (before[0].x, before[0].y), "the start stays");
}

#[test]
fn the_corner_handle_resizes_around_the_opposite_corner() {
    let Some(mut e) = Editor::new() else { return };
    let who = Selection::Actor(e.app.scene().actors[0].id.clone());
    e.app.selected = who.clone();
    (0..3).for_each(|_| e.step(vec![]));
    let c = e.app.corners(&who, 0.0).unwrap();
    let (pos, scale) = e.on_stage(c[3].0, c[3].1);
    e.drag(pos, Vec2::new(-40.0, 20.0) * scale);
    let d = e.app.corners(&who, 0.0).unwrap();
    assert!((d[1].0 - c[1].0).abs() < 1.5 && (d[1].1 - c[1].1).abs() < 1.5, "{c:?} {d:?}");
    let ratio = |c: &[(f32, f32); 4]| (c[1].0 - c[0].0) / (c[2].1 - c[1].1);
    assert!((ratio(&c) - ratio(&d)).abs() < 0.01, "proportions are kept");
    assert!(e.app.scene().actors[0].scale > 1.01);
}

#[test]
fn copy_and_paste_work_for_objects_and_scenes() {
    let Some(mut e) = Editor::new() else { return };
    e.app.selected = Selection::Actor(e.app.scene().actors[0].id.clone());
    e.step(vec![Event::Copy]);
    e.step(vec![Event::Paste(CLIP_TEXT.into())]);
    assert_eq!(e.app.scene().actors.len(), 2);
    e.step(vec![Event::Cut]);
    assert_eq!(e.app.scene().actors.len(), 1);
    e.app.selected = Selection::None;
    e.step(vec![Event::Copy]);
    e.step(vec![Event::Paste(CLIP_TEXT.into())]);
    assert_eq!((e.app.project.scenes.len(), e.app.scene_index), (2, 1));
    assert_ne!(e.app.project.scenes[0].id, e.app.project.scenes[1].id);
}

#[test]
fn a_tray_picture_can_be_dragged_onto_the_stage() {
    let Some(mut e) = Editor::new() else { return };
    e.app.tray = TrayTab::Props;
    (0..3).for_each(|_| e.step(vec![]));
    let (pos, _) = e.on_stage(120.0, 90.0);
    let first = Pos2::new(150.0, 140.0);
    e.drag(first, pos - first);
    let what = e.app.selected.clone();
    assert!(matches!(what, Selection::Prop(_)));
    let c = e.app.corners(&what, 0.0).unwrap();
    let middle = ((c[0].0 + c[2].0) * 0.5, (c[0].1 + c[2].1) * 0.5);
    assert!((middle.0 - 120.0).abs() < 1.0 && (middle.1 - 90.0).abs() < 1.0, "{middle:?}");
}

#[test]
fn every_kind_of_settings_draws() {
    let Some(mut e) = Editor::new() else { return };
    let effect = e.app.catalog.effects.iter().find(|x| x.id == "earthquake").cloned().unwrap();
    let (prop, sound) = (e.app.catalog.props[0].clone(), e.app.catalog.sounds[0].clone());
    e.app.add_item(TrayItem::Effect(effect), None);
    let mut all = vec![e.app.selected.clone()];
    for item in [TrayItem::Prop(prop), TrayItem::Sound(sound), TrayItem::Bubble(BubbleKind::Shout)] {
        e.app.add_item(item, None);
        all.push(e.app.selected.clone());
    }
    e.app.add_camera_move(CameraMove::Zoom);
    all.push(e.app.selected.clone());
    all.push(Selection::Scene);
    all.push(Selection::Actor(e.app.scene().actors[0].id.clone()));
    e.app.history.reset(&e.app.project);
    for what in all {
        for tab in [PanelTab::Actions, PanelTab::Voice, PanelTab::Moves, PanelTab::More] {
            (e.app.selected, e.app.panel_tab) = (what.clone(), tab);
            (0..3).for_each(|_| e.step(vec![]));
            assert_eq!(e.app.selected, what);
        }
    }
    e.app.timeline_objects = true;
    e.app.through_camera = true;
    (0..3).for_each(|_| e.step(vec![]));
    assert!(!e.app.history.is_unsaved(&e.app.project), "looking changes nothing");
}

#[test]
fn the_preview_plays_the_movie_and_returns_to_editing() {
    let Some(mut e) = Editor::new() else { return };
    e.app.project.scenes[0].duration = 0.3;
    e.app.open_preview(0.0);
    e.step(vec![]);
    assert!(e.app.playing && e.app.preview_open);
    std::thread::sleep(Duration::from_millis(350));
    (0..3).for_each(|_| e.step(vec![]));
    assert!(!e.app.playing, "it stops at the end");
    e.key(Key::Space, Modifiers::NONE);
    assert!(e.app.playing);
    e.key(Key::Escape, Modifiers::NONE);
    assert!(!e.app.preview_open && !e.app.playing);
}

#[test]
fn scenes_are_added_moved_and_removed() {
    let Some(mut e) = Editor::new() else { return };
    let who = e.app.scene().actors[0].character_id.clone();
    e.app.add_scene(0, AddScene::Continue);
    assert_eq!(e.app.scene_index, 1);
    assert_eq!(e.app.scene().actors[0].character_id, who, "the story goes on");
    e.app.add_scene(1, AddScene::Blank);
    assert!(e.app.scene().actors.is_empty() && e.app.scene().background.is_none());
    let blank = e.app.scene().id.clone();
    e.app.move_scene(2, 0);
    assert_eq!((e.app.scene_index, e.app.scene().id.clone()), (0, blank));
    e.app.history.commit(&e.app.project);
    e.app.delete_scene(0);
    assert_eq!(e.app.project.scenes.len(), 2);
    e.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(e.app.project.scenes.len(), 3);
}

#[test]
fn spoken_lines_follow_each_other_and_stretch_the_scene() {
    let Some(mut e) = Editor::new() else { return };
    let id = e.app.scene().actors[0].id.clone();
    e.app.project.scenes[0].duration = 1.0;
    e.app.say(&id, "This is the first thing I have to say.");
    e.app.say(&id, "And this is the second one.");
    let speech = e.app.scene().actors[0].speech.clone();
    assert_eq!(speech.len(), 2);
    assert!(speech[0].duration > 1.0, "as long as it takes to say");
    assert!((speech[1].time - speech[0].duration).abs() < 0.01);
    let end = speech[1].time + speech[1].duration;
    assert!(e.app.scene().duration >= end - 0.001);
}

/// The editor has to stay quick with a whole movie open.
#[test]
fn drawing_a_frame_is_quick_with_a_movie_open() {
    let (Some(mut e), Some(path)) = (Editor::new(), movie("VIDEO1.zip")) else {
        return;
    };
    e.drop_file(&path);
    e.wait_for("the import", |a| a.project.assets_root.is_some());
    e.app.selected = Selection::Actor(e.app.scene().actors[0].id.clone());
    (0..20).for_each(|_| {
        e.step(vec![]);
        std::thread::sleep(Duration::from_millis(20));
    });
    let started = Instant::now();
    (0..50).for_each(|_| e.step(vec![]));
    let each = started.elapsed() / 50;
    eprintln!("idle frame: {each:?}");
    let t = Instant::now();
    for _ in 0..20 {
        e.app.move_selected(Vec2::new(1.0, 0.0));
        e.step(vec![]);
    }
    let edit = t.elapsed() / 20;
    eprintln!("editing frame: {edit:?}");
    assert!(each < Duration::from_millis(16) && edit < Duration::from_millis(60));
}

/// Deleting from the menu happens while the scenes are being drawn.
#[test]
fn a_scene_can_be_deleted_from_its_menu() {
    let Some(mut e) = Editor::new() else { return };
    e.app.add_scene(0, AddScene::Continue);
    e.app.add_scene(1, AddScene::Continue);
    e.app.go_to_scene(0);
    (0..3).for_each(|_| e.step(vec![]));
    let id = e.app.project.scenes[0].id.clone();
    let tile = e.ctx.read_response(crate::timeline::bar_id("scene", &id)).unwrap().rect;
    let pos = tile.center();
    let press = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    e.step(vec![Event::PointerMoved(pos)]);
    e.step(vec![press(true)]);
    e.step(vec![press(false)]);
    (0..3).for_each(|_| e.step(vec![]));
    let delete = e.find_text("Delete").expect("the menu is open");
    e.click(delete);
    assert_eq!(e.app.project.scenes.len(), 2);
    assert!(e.app.project.scenes.iter().all(|s| s.id != id));
}

/// Clicks, drags and types at random; nothing the user does may crash the
/// editor. It presses every button, so run it without access to the sound and
/// video programs and away from the real home folder:
/// `HOME=/tmp/x PATH=/none <test binary> --ignored monkey`
#[test]
#[ignore]
fn monkey() {
    let seed = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (first, rounds, steps) = (seed("SEED", 1), seed("ROUNDS", 10), seed("STEPS", 600));
    for seed in first..first + rounds {
        eprintln!("seed {seed}");
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut roll = |n: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) % n
        };
        let mut e = Editor::new().expect("needs the classic assets");
        let mut pos = Pos2::new(700.0, 300.0);
        for _ in 0..steps {
            if roll(3) > 0 {
                // Stay close now and then, to hit menus and handles.
                pos = if roll(2) == 0 {
                    pos + Vec2::new(roll(160) as f32 - 60.0, roll(200) as f32 - 60.0)
                } else {
                    Pos2::new(roll(1440) as f32, roll(900) as f32)
                };
                pos = pos.clamp(Pos2::ZERO, Pos2::new(1439.0, 899.0));
            }
            let button = if roll(4) == 0 { PointerButton::Secondary } else { PointerButton::Primary };
            let press = |pos, pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            match roll(12) {
                0 | 1 => {
                    let by = Vec2::new(roll(500) as f32 - 250.0, roll(400) as f32 - 200.0);
                    e.drag(pos, by);
                }
                2 => {
                    let keys = [Key::Delete, Key::Z, Key::Y, Key::Space, Key::Escape, Key::ArrowLeft, Key::Enter, Key::K, Key::L];
                    let key = keys[roll(keys.len() as u64) as usize];
                    let command = matches!(key, Key::Z | Key::Y);
                    e.key(key, if command { Modifiers::COMMAND } else { Modifiers::NONE });
                }
                3 => e.step(vec![[Event::Copy, Event::Cut, Event::Paste(CLIP_TEXT.into())][roll(3) as usize].clone()]),
                4 => e.step(vec![Event::Text("7é".into())]),
                _ => {
                    e.step(vec![Event::PointerMoved(pos)]);
                    e.step(vec![press(pos, true)]);
                    e.step(vec![press(pos, false)]);
                    e.step(vec![]);
                }
            }
            // Keep the project small enough to go on quickly.
            if e.app.project.scenes.len() > 12 {
                e.app.run_pending(Pending::New, &e.ctx.clone());
            }
        }
    }
}

fn in_creator(theme: &str, close_up: bool) -> Option<Editor> {
    let mut e = Editor::new()?;
    if theme != e.app.catalog.id {
        e.app.load_theme(theme);
    }
    e.app.new_character();
    e.app.creator.animating = false;
    e.app.creator.close_up = close_up;
    (0..3).for_each(|_| e.step(vec![]));
    Some(e)
}

/// Window position of a part, from the frame drawn around it.
fn part_on_screen(e: &mut Editor, category: &str) -> Rect {
    e.app.creator.category = category.into();
    e.step(vec![]);
    let frame = e.app.creator.frame;
    frame.unwrap_or_else(|| panic!("no frame around {category}"))
}

/// Parts are picked up on the character itself, as in the original creator.
#[test]
fn parts_are_moved_resized_and_turned_on_the_character() {
    let Some(mut e) = in_creator("custom", true) else { return };
    let before = e.app.creator.character.clone();
    let nose = part_on_screen(&mut e, "nose");
    e.app.creator.category = "hair".into();
    e.step(vec![]);
    e.drag(nose.center(), Vec2::new(30.0, -24.0));
    assert_eq!(e.app.creator.category, "nose", "dragging picks the part up");
    let part = e.app.creator.character.parts["nose"].clone();
    assert!(part.x > 2.0 && part.y < -1.5, "{part:?}");
    let moved = part_on_screen(&mut e, "nose").center() - nose.center();
    assert!((moved - Vec2::new(30.0, -24.0)).length() < 5.0, "it stays under the pointer: {moved:?}");

    let eyes = part_on_screen(&mut e, "eye");
    e.drag(eyes.right_bottom(), Vec2::new(25.0, 15.0));
    let eye = e.app.creator.character.parts["eye"].clone();
    assert!(eye.scale_x > before.parts["eye"].scale_x * 1.1, "{eye:?}");
    let grown = part_on_screen(&mut e, "eye");
    assert!(grown.width() > eyes.width() + 10.0, "{eyes:?} {grown:?}");

    let hair = part_on_screen(&mut e, "hair");
    e.drag(hair.center_top() - Vec2::new(0.0, 16.0), Vec2::new(60.0, 20.0));
    assert!(e.app.creator.character.parts["hair"].rotation > 5.0);

    let after = e.app.creator.character.clone();
    for _ in 0..3 {
        e.key(Key::Z, Modifiers::COMMAND);
    }
    assert_eq!(e.app.creator.character, before, "one step for each drag");
    e.key(Key::Y, Modifiers::COMMAND);
    e.key(Key::Y, Modifiers::COMMAND);
    e.key(Key::Y, Modifiers::COMMAND);
    assert_eq!(e.app.creator.character, after);
}

#[test]
fn the_whole_head_is_dragged_from_its_own_tab() {
    let Some(mut e) = in_creator("action", false) else { return };
    let head = part_on_screen(&mut e, crate::creator::FIGURE);
    e.drag(head.center(), Vec2::new(0.0, -30.0));
    let (x, y) = e.app.creator.character.figure.head_at;
    assert!(x.abs() < 0.5 && y < -10.0, "{x} {y}");
    let now = part_on_screen(&mut e, crate::creator::FIGURE);
    assert!((now.center().y - head.center().y + 30.0).abs() < 3.0);
    e.drag(now.right_bottom(), Vec2::new(40.0, 40.0));
    assert!(e.app.creator.character.figure.head.0 > 1.1);
}

/// Every theme has clothes that fit the body, and all of them can be worn.
#[test]
fn the_creator_dresses_every_theme() {
    for theme in ["custom", "action", "chibi", "ninja", "anime", "ninjaanime", "spacecitizen"] {
        let Some(mut e) = in_creator(theme, false) else { return };
        let catalog = e.app.catalog.clone();
        for shape in &catalog.bodyshapes {
            e.app.creator.character =
                Character::from_bodyshape(&catalog, shape, "char_test", "Test");
            e.step(vec![]);
            let parts = &e.app.creator.anatomy.parts;
            let has = |names: [&str; 2]| parts.iter().any(|(k, _)| names.contains(&k.as_str()));
            assert!(has(["upper_body", "GoUpper"]), "{theme}/{} has no top: {parts:?}", shape.id);
            assert!(has(["lower_body", "GoLower"]), "{theme}/{} has no bottoms", shape.id);
            assert!(has(["eye", "eye"]), "{theme}/{} has no eyes", shape.id);
        }
    }
}

/// The eye button turns the eyes to the viewer. It hides nobody.
#[test]
fn the_eye_button_looks_at_the_camera() {
    let Some(mut e) = Editor::new() else { return };
    let id = e.app.scene().actors[0].id.clone();
    e.app.selected = Selection::Actor(id.clone());
    e.step(vec![]);
    let frame = |e: &mut Editor| {
        let p = e.app.project.clone();
        e.app.renderer.render_project(&p, 0.0, 1100, 720)
    };
    let away = frame(&mut e);
    let eye = e.ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("Look at the camera")));
    e.click(eye.expect("the eye button").center());
    let actor = e.app.scene().actor(&id).unwrap();
    assert!(actor.look_at_camera && !actor.hidden);
    let at = frame(&mut e);
    let changed = away.pixels().iter().zip(at.pixels()).filter(|(a, b)| a != b).count();
    assert!((20..6000).contains(&changed), "only the eyes change: {changed} pixels");
}

/// Pointing at an action shows it on the stage, in the size and place the
/// character has there. Choosing it changes only the action.
#[test]
fn actions_are_tried_on_the_stage_before_they_are_chosen() {
    let Some(mut e) = Editor::new() else { return };
    let id = e.app.scene().actors[0].id.clone();
    (e.app.scene_mut().actors[0].scale, e.app.scene_mut().actors[0].flip) = (0.6, true);
    let before = e.app.scene().actors[0].clone();
    e.app.selected = Selection::Actor(id.clone());
    e.step(vec![]);
    let kneel = e.find_text("Kneel down 2").expect("an action") - Vec2::new(0.0, 40.0);
    e.step(vec![Event::PointerMoved(kneel)]);
    e.step(vec![]);
    let tried = e.app.tryout.clone().expect("shown on the stage");
    assert_eq!(tried.0, id);
    assert_ne!(tried.1, before.cues[0].action_id);
    assert_eq!(e.app.scene().actors[0].cues[0].action_id, before.cues[0].action_id);
    e.click(kneel);
    let after = &e.app.scene().actors[0];
    assert_eq!(after.cues[0].action_id, tried.1);
    assert_eq!((after.x, after.y, after.scale, after.flip), (before.x, before.y, 0.6, true));
    e.step(vec![Event::PointerMoved(Pos2::new(900.0, 400.0))]);
    e.step(vec![]);
    assert!(e.app.tryout.is_none());
}

/// A scene of the Cartoon Classics with the given background and nobody in it.
fn cartoon_classics(background: &str) -> Option<Editor> {
    let mut e = Editor::new()?;
    e.app.prefs.live_backdrops = false;
    e.app.load_theme("retro");
    let catalog = e.app.catalog.clone();
    let mut all = catalog.composites.iter().chain(&catalog.backgrounds);
    let entry = all.find(|b| b.file.ends_with(background))?.clone();
    let height = e.app.project.height;
    let scene = e.app.scene_mut();
    (scene.actors, scene.props) = (Vec::new(), Vec::new());
    scene.set_background(Some(zapper_core::SceneBackground::from_entry(&entry)), height);
    scene.props.clear();
    e.app.mark_dirty();
    (0..3).for_each(|_| e.step(vec![]));
    Some(e)
}

/// A point of the stage where the pointer is over a drawing of the backdrop,
/// or over its wall.
fn spot(e: &mut Editor, wanted: fn(&Selection) -> bool) -> (Pos2, Selection) {
    let (w, h) = e.app.stage_size();
    for y in (4..(h / 8.0) as i32 - 4).rev() {
        for x in 4..(w / 8.0) as i32 - 4 {
            let at = (x as f32 * 8.0, y as f32 * 8.0);
            let what = e.app.hit_test(at.0, at.1);
            if wanted(&what) {
                return (e.on_stage(at.0, at.1).0, what);
            }
        }
    }
    panic!("nothing like that on the stage");
}

#[test]
fn drawings_in_a_background_are_dragged_resized_and_put_back() {
    let Some(mut e) = cartoon_classics("bar.swf") else { return };
    let (pos, what) = spot(&mut e, |s| matches!(s, Selection::BackdropPart(_)));
    let Selection::BackdropPart(depth) = what else { unreachable!() };
    let scale = e.on_stage(0.0, 0.0).1;
    let before = e.app.corners(&what, 0.0).unwrap();
    e.drag(pos, Vec2::new(50.0, -30.0) * scale);
    assert_eq!(e.app.selected, what);
    let part = e.app.scene().background.as_ref().unwrap().parts[&depth].clone();
    assert!((part.x - 50.0).abs() < 1.0 && (part.y + 30.0).abs() < 1.0, "{part:?}");
    let after = e.app.corners(&what, 0.0).unwrap();
    assert!((after[0].0 - before[0].0 - 50.0).abs() < 1.0, "{before:?} {after:?}");

    // The corner opposite the one that is pulled stays where it is.
    let handle = e.on_stage(after[2].0, after[2].1).0;
    e.drag(handle, Vec2::new(40.0, 40.0) * scale);
    let bigger = e.app.corners(&what, 0.0).unwrap();
    assert!(bigger[2].0 - after[2].0 > 10.0, "{after:?} {bigger:?}");
    assert!((bigger[0].0 - after[0].0).abs() < 1.5, "{after:?} {bigger:?}");
    assert!((bigger[0].1 - after[0].1).abs() < 1.5, "{after:?} {bigger:?}");

    e.key(Key::Delete, Modifiers::NONE);
    assert!(e.app.scene().background.as_ref().unwrap().parts[&depth].removed);
    e.key(Key::Z, Modifiers::COMMAND);
    assert!(!e.app.scene().background.as_ref().unwrap().parts[&depth].removed);
    crate::edit::put_back(e.app.scene_mut(), &what);
    assert!(e.app.scene().background.as_ref().unwrap().parts.is_empty());
}

#[test]
fn the_whole_background_moves_only_once_it_is_selected() {
    let Some(mut e) = cartoon_classics("bar.swf") else { return };
    let (pos, _) = spot(&mut e, |s| *s == Selection::Backdrop);
    let scale = e.on_stage(0.0, 0.0).1;
    let place = |e: &Editor| {
        let bg = e.app.scene().background.clone().unwrap();
        (bg.x, bg.y)
    };
    e.drag(pos, Vec2::new(30.0, 20.0) * scale);
    assert_eq!((e.app.selected.clone(), place(&e)), (Selection::None, (0.0, 0.0)));
    e.click(pos);
    assert_eq!(e.app.selected, Selection::Backdrop);
    e.drag(pos, Vec2::new(30.0, 20.0) * scale);
    let (x, y) = place(&e);
    assert!((x - 30.0).abs() < 1.0 && (y - 20.0).abs() < 1.0, "{x} {y}");
}

/// Backgrounds run on while a scene is being edited, without changing it.
#[test]
fn backgrounds_move_while_editing() {
    let Some(mut e) = cartoon_classics("bar.swf") else { return };
    e.step(vec![]);
    assert_eq!(e.app.idle.1, 0.0);
    e.app.prefs.live_backdrops = true;
    let before = (e.app.time, e.app.project.clone());
    e.wait_for("the background to move", |a| a.idle.1 > 0.3);
    assert_eq!(e.app.time, before.0);
    assert_eq!(serde_json::to_string(&e.app.project).unwrap(), serde_json::to_string(&before.1).unwrap());
}

#[test]
fn a_dragged_character_snaps_to_the_middle_of_the_screen() {
    let Some(mut e) = Editor::new() else { return };
    e.app.prefs.snap_objects = false;
    let (w, _) = e.app.stage_size();
    let Some(id) = e.put_character() else { return };
    let what = Selection::Actor(id.clone());
    e.app.selected = what.clone();
    e.step(vec![]);
    let middle = |e: &mut Editor| {
        let t = e.app.local_time();
        let c = e.app.corners(&what, t).unwrap();
        crate::snap::around(&c).center()
    };
    let now = middle(&mut e);
    let (from, scale) = e.on_stage(now.x, now.y);
    // Almost to the middle: a few points are missing.
    e.drag(from, Vec2::new((w * 0.5 - now.x) * scale - 3.0, 0.0));
    assert!((middle(&mut e).x - w * 0.5).abs() < 0.05, "{}", middle(&mut e).x);
    // With snapping off it stays where it was dropped.
    e.app.prefs.snap_camera = false;
    let x = middle(&mut e).x;
    let (from, scale) = e.on_stage(x, now.y);
    e.drag(from, Vec2::new(3.0, 0.0) + Vec2::new(5.0, 0.0));
    assert!((middle(&mut e).x - (w * 0.5 + 8.0 / scale)).abs() < 0.1);
}

#[test]
fn the_end_of_a_scene_never_changes_the_speed() {
    let Some(mut e) = Editor::new() else { return };
    let Some(id) = e.put_character() else { return };
    e.app.project.scenes[0].duration = 2.0;
    let what = Selection::Actor(id.clone());
    crate::edit::add_movement(e.app.scene_mut(), &what, 550.0);
    let mut bang = zapper_core::SoundClip::new("missing.mp3", "Bang", 2.5);
    bang.file = Some("missing.mp3".into());
    let bang_id = bang.id.clone();
    e.app.put_sound(bang);
    assert_eq!(e.app.project.scenes[0].duration, 2.5, "room for the whole sound");
    e.step(vec![]);
    e.step(vec![]);
    let seen = |e: &Editor| {
        let a = e.app.scene().actor(&id).unwrap();
        (a.motion.as_ref().unwrap().keys[1].t, a.cues[0].speed)
    };
    let before = seen(&e);
    let scene = e.app.project.scenes[0].id.clone();
    let zoom = e.app.timeline_zoom;
    let grip = |e: &Editor, kind: &str, id: &str| {
        let id = crate::timeline::bar_id(kind, id);
        e.ctx.read_response(id).unwrap().rect.center()
    };
    let length = |e: &Editor| e.app.project.scenes[0].duration;
    let at = grip(&e, "scene_end", &scene);
    e.drag(at, Vec2::new(2.0 * zoom, 0.0));
    assert!((length(&e) - 4.5).abs() < 0.07, "{} at {at:?}", length(&e));
    assert_eq!(seen(&e), before);
    // Back further than the sound lasts: nothing is cut off.
    let at = grip(&e, "scene_end", &scene);
    e.drag(at, Vec2::new(-4.0 * zoom, 0.0));
    assert_eq!((length(&e), seen(&e)), (2.5, before));
    // The sound moves on and the movie waits for its end.
    e.step(vec![]);
    let at = grip(&e, "sound", &bang_id);
    e.drag(at, Vec2::new(zoom, 0.0));
    assert!((length(&e) - 3.5).abs() < 0.07, "{}", length(&e));
    assert_eq!(seen(&e), before);
}

#[test]
fn both_ends_of_a_sound_can_be_cropped() {
    let Some(mut e) = Editor::new() else { return };
    e.app.project.scenes[0].duration = 8.0;
    let mut sound = zapper_core::SoundClip::new("missing.mp3", "A", 4.0);
    sound.start = 1.0;
    let id = sound.id.clone();
    e.app.project.scenes[0].sounds.push(sound);
    e.step(vec![]);
    e.step(vec![]);
    let zoom = e.app.timeline_zoom;
    let grip = |e: &Editor, name: &str| {
        e.ctx.read_response(crate::timeline::bar_id(name, &id)).unwrap().rect.center()
    };
    let at = grip(&e, "sound_start");
    e.drag(at, Vec2::new(zoom, 0.0));
    let at = grip(&e, "sound_end");
    e.drag(at, Vec2::new(-zoom, 0.0));
    let s = &e.app.project.scenes[0].sounds[0];
    assert_eq!((s.start, s.trim, s.duration), (2.0, 1.0, 2.0));
}

/// Every part that can be chosen has a picture of its own.
#[test]
fn every_part_of_every_theme_has_a_picture() {
    for theme in ["custom", "action", "chibi", "ninja", "anime", "ninjaanime", "spacecitizen"] {
        let Some(mut e) = in_creator(theme, false) else { return };
        let catalog = e.app.catalog.clone();
        let mut blank = Vec::new();
        for shape in &catalog.bodyshapes {
            let plain = Character::from_bodyshape(&catalog, shape, "char_test", "Test");
            for category in crate::creator::creator_categories(&catalog) {
                for part in crate::creator::choices(&catalog, &plain, &category) {
                    if part.id == crate::creator::BLANK {
                        continue;
                    }
                    e.app.creator.character = plain.clone();
                    e.app.creator.set_part(&catalog, &category, &part.id);
                    let key = e.app.creator.active_key(&category);
                    let look = e.app.creator.character.clone();
                    let picture = e.app.renderer.part_picture(&look, &key, 48);
                    if picture.is_none_or(|p| p.pixels().iter().all(|p| p.alpha() == 0)) {
                        blank.push(format!("{}/{category}/{}", shape.id, part.id));
                    }
                }
            }
        }
        assert!(blank.is_empty(), "{theme}: {} blank: {blank:?}", blank.len());
    }
}

/// The round buttons, the arrows beside them and the pad.
#[test]
fn the_creator_is_worked_like_the_original() {
    let Some(mut e) = in_creator("custom", true) else { return };
    let spot = |e: &Editor, tip: &str| {
        let rect = e.ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(tip.to_string())));
        rect.unwrap_or_else(|| panic!("no {tip}")).center()
    };
    let at = spot(&e, "part:mouth");
    e.click(at);
    assert_eq!(e.app.creator.category, "mouth");
    let at = spot(&e, "The next part");
    e.click(at);
    assert_eq!(e.app.creator.category, "ear");
    let at = spot(&e, "Move, resize and turn this part");
    e.click(at);
    e.step(vec![]);
    let before = e.app.creator.character.parts["ear"].clone();
    for tip in ["Up", "Wider", "Turn right"] {
        let at = spot(&e, tip);
        e.click(at);
    }
    let after = e.app.creator.character.parts["ear"].clone();
    assert!((after.y - before.y + 1.0).abs() < 0.01, "{before:?} {after:?}");
    assert!((after.scale_x - before.scale_x - 0.01).abs() < 0.001);
    assert!((after.rotation - before.rotation - 1.0).abs() < 0.01);
    (0..3).for_each(|_| e.key(Key::Z, Modifiers::COMMAND));
    assert_eq!(e.app.creator.character.parts["ear"], before);
    let at = e.find_text("PREVIEW").expect("the preview button");
    e.click(at);
    (0..3).for_each(|_| e.step(vec![]));
    assert!(e.app.creator.trying);
    let run = e.find_text("Run 2").expect("an action") - Vec2::new(0.0, 40.0);
    e.click(run);
    assert!(e.app.creator.action.contains("run"), "{}", e.app.creator.action);
}

/// Props for the hand go there, stay there when saved, and can be swapped
/// along with the character.
#[test]
fn characters_hold_props_and_can_be_swapped() {
    let Some(mut e) = Editor::new() else { return };
    let Some(id) = e.put_character() else { return };
    let catalog = e.app.catalog.clone();
    let hammer = catalog.props.iter().find(|p| crate::panel::holdable(p)).expect("something to hold");
    let frame = |e: &mut Editor| {
        let p = e.app.project.clone();
        e.app.renderer.render_project(&p, 0.0, 550, 360)
    };
    let empty = frame(&mut e);
    let what = Selection::Actor(id.clone());
    let box_before = e.app.corners(&what, 0.0).unwrap();
    let middle = crate::snap::around(&box_before).center();
    let props = e.app.scene().props.len();
    e.app.add_item(TrayItem::Prop(hammer.clone()), Some((middle.x, middle.y)));
    assert_eq!(e.app.scene().actor(&id).unwrap().held.as_deref(), Some(hammer.id.as_str()));
    assert_eq!(e.app.scene().props.len(), props, "it did not land in the scene as well");
    let full = frame(&mut e);
    let changed = empty.pixels().iter().zip(full.pixels()).filter(|(a, b)| a != b).count();
    assert!(changed > 30, "the prop is seen: {changed}");
    assert_eq!(e.app.corners(&what, 0.0).unwrap(), box_before, "the frame stays");
    let saved = serde_json::to_string(&e.app.project).unwrap();
    let back: zapper_core::Project = serde_json::from_str(&saved).unwrap();
    assert_eq!(back.scenes[0].actor(&id).unwrap().held, e.app.scene().actor(&id).unwrap().held);

    let shape = catalog.bodyshapes.last().unwrap();
    let other = Character::from_bodyshape(&catalog, shape, "other", "Other");
    let before = e.app.scene().actor(&id).unwrap().clone();
    e.app.swap_character(&id, other);
    let after = e.app.scene().actor(&id).unwrap().clone();
    assert_eq!((after.x, after.y, after.held), (before.x, before.y, before.held));
    assert_eq!((after.character_id.as_str(), after.name.as_str()), ("other", "Other"));
    e.app.selected = what;
    (0..3).for_each(|_| e.step(vec![]));
}

#[test]
fn a_locked_object_cannot_be_picked_or_dragged() {
    let Some(mut e) = Editor::new() else { return };
    let a = e.app.scene().actors[0].clone();
    let who = Selection::Actor(a.id.clone());
    edit::set_locked(e.app.scene_mut(), &who, true);
    e.app.mark_dirty();
    let (pos, scale) = e.on_stage(a.x, a.y - 40.0);
    e.click(pos);
    assert_ne!(e.app.selected, who, "a click picked a locked character");
    // Chosen another way, it still stays where it is.
    e.app.selected = who.clone();
    (0..2).for_each(|_| e.step(vec![]));
    e.drag(pos, Vec2::new(60.0, -40.0) * scale);
    let after = &e.app.scene().actors[0];
    assert_eq!((after.x, after.y), (a.x, a.y), "a locked character moved");
}

#[test]
fn dragging_on_a_keyframe_moves_only_that_key() {
    let Some(mut e) = Editor::new() else { return };
    let who = Selection::Actor(e.app.scene().actors[0].id.clone());
    e.app.selected = who.clone();
    edit::add_movement(e.app.scene_mut(), &who, 550.0);
    let middle = edit::motion(e.app.scene(), &who).unwrap().keys[1].t * 0.5;
    assert_eq!(edit::add_key(e.app.scene_mut(), &who, middle), Some(1));
    e.app.mark_dirty();
    e.app.seek(middle);
    (0..3).for_each(|_| e.step(vec![]));
    let keys = |e: &Editor| edit::motion(e.app.scene(), &who).unwrap().keys.clone();
    let before = keys(&e);
    let c = e.app.corners(&who, middle).unwrap();
    let (pos, scale) = e.on_stage((c[0].0 + c[2].0) * 0.5, (c[0].1 + c[2].1) * 0.5);
    e.drag(pos, Vec2::new(40.0, 0.0) * scale);
    let after = keys(&e);
    assert!((after[1].x - before[1].x - 40.0).abs() < 1.0, "{before:?} {after:?}");
    assert_eq!((after[0].x, after[2].x), (before[0].x, before[2].x), "the other keys stay");
}

#[test]
fn keyframe_diamonds_can_be_dragged() {
    let Some(mut e) = Editor::new() else { return };
    let who = Selection::Actor(e.app.scene().actors[0].id.clone());
    e.app.selected = who.clone();
    let scene = e.app.scene_mut();
    scene.duration = 4.0;
    scene.actors[0].start = 0.0;
    // A still character gets its first key at the start along with this one.
    for t in [1.0, 2.0] {
        edit::add_key(scene, &who, t);
    }
    assert_eq!(edit::motion(e.app.scene(), &who).unwrap().keys.len(), 3);
    e.app.mark_dirty();
    (0..3).for_each(|_| e.step(vec![]));
    let diamond = e
        .ctx
        .read_response(crate::timeline::key_diamond_id(&who, 1))
        .expect("the middle keyframe has a diamond")
        .rect;
    let zoom = e.app.timeline_zoom;
    e.drag(diamond.center(), Vec2::new(0.5 * zoom, 0.0));
    let t = edit::motion(e.app.scene(), &who).unwrap().keys[1].t;
    assert!((t - 1.5).abs() < 0.05, "the keyframe is at {t}");
}

#[test]
fn k_adds_a_keyframe_at_the_playhead() {
    let Some(mut e) = Editor::new() else { return };
    let who = Selection::Actor(e.app.scene().actors[0].id.clone());
    e.app.scene_mut().actors[0].start = 0.0;
    e.app.scene_mut().duration = 4.0;
    e.app.selected = who.clone();
    e.app.seek(1.0);
    (0..2).for_each(|_| e.step(vec![]));
    e.key(Key::K, Modifiers::NONE);
    let times = |e: &Editor| edit::motion(e.app.scene(), &who).map(|m| m.keys.iter().map(|k| k.t).collect::<Vec<_>>());
    let keys = times(&e).expect("K made a keyframe");
    assert_eq!(keys.len(), 2);
    assert!(keys[0] == 0.0 && (keys[1] - 1.0).abs() < 1e-4, "{keys:?}");
    e.key(Key::K, Modifiers::NONE);
    assert_eq!(times(&e).unwrap().len(), 2, "the same key is not added twice");
    // Undo takes the keyframe away again.
    e.key(Key::Z, Modifiers::COMMAND);
    assert!(edit::motion(e.app.scene(), &who).is_none());
}

/// A character and a prop at the front of the scene: the prop in front.
fn two_in_front(e: &mut Editor) -> (Selection, Selection) {
    let scene = e.app.scene_mut();
    let top = scene.next_layer();
    scene.actors[0].layer = top;
    let mut prop = zapper_core::PropObject::new("x", "Box", top + 1);
    prop.id = "box".into();
    scene.props.push(prop);
    let actor = Selection::Actor(scene.actors[0].id.clone());
    e.app.prefs.show_layers = true;
    e.app.mark_dirty();
    // The setup is one step of its own, so undo after it undoes only the test.
    e.app.history.commit(&e.app.project);
    (0..3).for_each(|_| e.step(vec![]));
    (actor, Selection::Prop("box".into()))
}

fn row(e: &Editor, what: &Selection) -> Rect {
    e.ctx.read_response(crate::layers::row_id(what)).expect("a row in the Layers window").rect
}

#[test]
fn layers_window_restacks_by_dragging() {
    let Some(mut e) = Editor::new() else { return };
    let (actor, prop) = two_in_front(&mut e);
    assert_eq!(edit::layer_list(e.app.scene())[..2], [prop.clone(), actor.clone()]);
    let (from, onto) = (row(&e, &actor), row(&e, &prop));
    e.drag(from.center(), Vec2::new(0.0, onto.top() + 2.0 - from.center().y));
    assert_eq!(edit::layer_list(e.app.scene())[..2], [actor, prop], "the character went in front");
    e.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(edit::layer_list(e.app.scene())[0], Selection::Prop("box".into()), "undo puts it back");
}

#[test]
fn layers_window_selects_and_locks() {
    let Some(mut e) = Editor::new() else { return };
    let (actor, _) = two_in_front(&mut e);
    e.app.selected = Selection::None;
    e.click(row(&e, &actor).left_center() + Vec2::new(40.0, 0.0));
    assert_eq!(e.app.selected, actor);
    let lock = e.ctx.read_response(crate::layers::lock_id(&actor)).expect("a lock button").rect;
    e.click(lock.center());
    assert!(edit::is_locked(e.app.scene(), &actor));
    let show = e.ctx.read_response(crate::layers::show_id(&actor)).expect("a show box").rect;
    e.click(show.center());
    assert!(e.app.scene().actors[0].hidden, "unticked, it is hidden in the video");
    e.key(Key::L, Modifiers::NONE);
    assert!(!e.app.prefs.show_layers, "L closes the window");
}

#[test]
fn arrow_keys_do_not_move_a_locked_object() {
    let Some(mut e) = Editor::new() else { return };
    let a = e.app.scene().actors[0].clone();
    let who = Selection::Actor(a.id.clone());
    edit::set_locked(e.app.scene_mut(), &who, true);
    e.app.selected = who;
    (0..2).for_each(|_| e.step(vec![]));
    e.key(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(e.app.scene().actors[0].x, a.x, "a locked character was nudged");
}

#[test]
fn closing_layers_mid_drag_forgets_the_drag() {
    let Some(mut e) = Editor::new() else { return };
    let (actor, prop) = two_in_front(&mut e);
    let (from, onto) = (row(&e, &actor), row(&e, &prop));
    e.step(vec![Event::PointerMoved(from.center())]);
    e.step(vec![Editor::button(from.center(), true)]);
    for i in 1..=6 {
        e.step(vec![Event::PointerMoved(from.center() + Vec2::new(0.0, (onto.top() - from.center().y) * i as f32 / 6.0))]);
    }
    e.app.prefs.show_layers = false;
    e.step(vec![]);
    e.step(vec![Editor::button(onto.min + Vec2::new(5.0, 2.0), false)]);
    e.app.prefs.show_layers = true;
    (0..3).for_each(|_| e.step(vec![]));
    assert_eq!(edit::layer_list(e.app.scene())[..2], [prop, actor], "an old drag came back");
}

/// The original Studio starts every new video with a scene of 60 frames.
#[test]
fn a_new_video_starts_with_a_scene_of_two_and_a_half_seconds() {
    let Some(e) = Editor::new() else { return };
    assert_eq!(e.app.project.scenes.len(), 1);
    assert!((e.app.project.scenes[0].duration - 2.5).abs() < 1e-6, "{}", e.app.project.scenes[0].duration);
    assert_eq!(crate::edit::NEW_SCENE, 2.5);
}

/// Hats and glasses dropped on a character go on their head, as in the
/// original, and stay through saving, swapping and undo.
#[test]
fn characters_wear_headgear_dropped_on_them() {
    let Some(mut e) = Editor::new() else { return };
    let Some(id) = e.put_character() else { return };
    let catalog = e.app.catalog.clone();
    let Some(crown) = catalog.props.iter().find(|p| crate::panel::wearable(p)) else { return };
    e.app.history.commit(&e.app.project);
    let frame = |e: &mut Editor| {
        let p = e.app.project.clone();
        e.app.renderer.render_project(&p, 0.0, 550, 360)
    };
    let bare = frame(&mut e);
    let what = Selection::Actor(id.clone());
    let middle = crate::snap::around(&e.app.corners(&what, 0.0).unwrap()).center();
    let props = e.app.scene().props.len();
    e.app.add_item(TrayItem::Prop(crown.clone()), Some((middle.x, middle.y)));
    assert_eq!(e.app.scene().actor(&id).unwrap().worn.as_deref(), Some(crown.id.as_str()));
    assert_eq!(e.app.scene().props.len(), props, "it did not land in the scene as well");
    assert_eq!(e.app.selected, what);
    let worn = frame(&mut e);
    let changed = bare.pixels().iter().zip(worn.pixels()).filter(|(a, b)| a != b).count();
    assert!(changed > 30, "it is seen: {changed}");

    let saved = serde_json::to_string(&e.app.project).unwrap();
    let back: zapper_core::Project = serde_json::from_str(&saved).unwrap();
    assert_eq!(back.scenes[0].actor(&id).unwrap().worn.as_deref(), Some(crown.id.as_str()));

    e.app.history.commit(&e.app.project);
    let shape = catalog.bodyshapes.last().unwrap();
    e.app.swap_character(&id, Character::from_bodyshape(&catalog, shape, "other", "Other"));
    assert_eq!(e.app.scene().actor(&id).unwrap().worn.as_deref(), Some(crown.id.as_str()));
    e.app.history.commit(&e.app.project);
    // Undo takes back the swap, then the hat.
    e.key(Key::Z, Modifiers::COMMAND);
    e.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(e.app.scene().actor(&id).unwrap().worn, None);

    // Dropped away from everybody, it is an ordinary prop.
    e.app.add_item(TrayItem::Prop(crown.clone()), Some((5.0, 5.0)));
    assert_eq!(e.app.scene().props.len(), props + 1);
    assert_eq!(e.app.scene().actor(&id).unwrap().worn, None);
}

/// The Headgear menu of the ACTIONS tab puts things on and takes them off.
#[test]
fn the_headgear_menu_puts_on_and_takes_off() {
    let Some(mut e) = Editor::new() else { return };
    let Some(id) = e.put_character() else { return };
    let catalog = e.app.catalog.clone();
    let Some(hat) = catalog.props.iter().find(|p| crate::panel::wearable(p)) else { return };
    e.app.selected = Selection::Actor(id.clone());
    e.app.panel_tab = PanelTab::Actions;
    (0..3).for_each(|_| e.step(vec![]));
    assert!(e.find_text("Headgear").is_some(), "the row is labelled");
    // The lower of the two menus showing "Nothing" is the one for the head.
    let menus = e.find_all_text("Nothing");
    assert_eq!(menus.len(), 2, "one for the hand, one for the head");
    let head = menus.iter().copied().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    e.click(head);
    let item = e.find_text(&hat.name).expect("the hat is offered");
    e.click(item);
    assert_eq!(e.app.scene().actor(&id).unwrap().worn.as_deref(), Some(hat.id.as_str()));
    assert_eq!(e.app.scene().actor(&id).unwrap().held, None, "the hand is empty still");
    (0..2).for_each(|_| e.step(vec![]));
    let menu = e.find_text(&crate::app::truncate(&hat.name, 20)).expect("the menu shows the hat");
    let hand = e.find_all_text("Nothing");
    assert_eq!(hand.len(), 1, "only the hand's menu says Nothing now");
    e.click(menu);
    let nothing = e.find_all_text("Nothing").into_iter().find(|p| *p != hand[0]).expect("Nothing is offered");
    e.click(nothing);
    assert_eq!(e.app.scene().actor(&id).unwrap().worn, None);
}

/// The theme menu changes what the tray shows. The video stays, and can have
/// things from many themes, like in the original.
#[test]
fn the_theme_menu_shows_another_theme_in_the_same_video() {
    let Some(mut e) = Editor::new() else { return };
    e.app.load_theme("custom");
    (0..2).for_each(|_| e.step(vec![]));
    let before = e.app.project.clone();
    let menu = e.find_text("Comedy World").expect("the theme menu");
    e.click(menu);
    let anime = e.app.catalogs.summary("anime").map(|s| s.name.clone()).expect("anime is installed");
    let item = e.find_all_text(&anime).into_iter().last().expect("Anime is offered");
    e.click(item);
    (0..2).for_each(|_| e.step(vec![]));
    assert_eq!(e.app.shelf.id, "anime", "the tray shows anime");
    assert_eq!(e.app.catalog.id, "custom", "the video keeps its theme");
    assert_eq!(e.app.project.id, before.id, "no new video");
    let json = |p: &zapper_core::Project| serde_json::to_string(&p.scenes).unwrap();
    assert_eq!(json(&e.app.project), json(&before), "nothing in the video changed");
    assert!(e.find_text(&anime).is_some(), "the menu names the theme shown");
}

/// Characters, props and backgrounds from another theme go into the video,
/// are saved with their theme and are drawn.
#[test]
fn things_from_another_theme_join_the_video() {
    let Some(mut e) = Editor::new() else { return };
    e.app.load_theme("custom");
    e.app.show_theme("anime");
    let shelf = e.app.shelf.clone();
    let shape = shelf.bodyshapes.first().expect("anime has characters");
    let character = Character::from_bodyshape(&shelf, shape, "anime_one", "Anime one");
    e.app.add_item(TrayItem::Character(Box::new(character)), None);
    let actor = e.app.scene().actors.last().unwrap().clone();
    let cast = e.app.project.character(&actor.character_id).unwrap().clone();
    assert_eq!(cast.theme_id, "anime");
    // Its own actions are offered, and it starts in its own standing.
    let actions = e.app.actions_of(&cast);
    assert!(actions.iter().any(|a| a.0 == shape.default_action), "anime actions");
    assert_eq!(actor.cues[0].action_id, shape.default_action);

    let prop = shelf.props.iter().find(|p| p.tags.is_empty() && p.id.starts_with("anime.")).unwrap().clone();
    assert!(prop.id.starts_with("anime."), "a prop from another theme is named with it: {}", prop.id);
    e.app.add_item(TrayItem::Prop(prop.clone()), None);
    assert_eq!(e.app.scene().props.last().unwrap().asset_id, prop.id);
    // Shared ones are named `common.file`.
    assert!(shelf.backgrounds.iter().all(|b| b.id.starts_with("anime.") || b.id.starts_with("common.")));
    let bg = shelf.composites.first().unwrap().clone();
    e.app.add_item(TrayItem::Background(bg), None);
    let asset = e.app.scene().background.as_ref().unwrap().asset_id.clone();
    assert!(asset.starts_with("anime."), "{asset}");

    // Saved and opened again, it looks the same.
    let saved = serde_json::to_string(&e.app.project).unwrap();
    let back: zapper_core::Project = serde_json::from_str(&saved).unwrap();
    assert_eq!(back.theme_id, "custom");
    let picture = |e: &mut Editor, p: &zapper_core::Project| e.app.renderer.render_project(p, 0.0, 550, 360);
    // The first picture is drawn straight from the files, later ones from
    // what is kept: compare those.
    let current = e.app.project.clone();
    picture(&mut e, &current);
    let now = picture(&mut e, &current);
    let again = picture(&mut e, &back);
    assert!(now.data() == again.data());
    let mut bare = back.clone();
    bare.scenes[0].actors.retain(|a| a.id != actor.id);
    let without = picture(&mut e, &bare);
    assert!(now.data() != without.data(), "the anime character is drawn");
}

/// A hat of one theme can go on a character of another.
#[test]
fn headgear_from_another_theme_fits_any_character() {
    let Some(mut e) = Editor::new() else { return };
    e.app.load_theme("custom");
    let Some(id) = e.put_character() else { return };
    e.app.show_theme("domo");
    let Some(hat) = e.app.shelf.props.iter().find(|p| crate::panel::wearable(p)).cloned() else { return };
    let what = Selection::Actor(id.clone());
    let middle = crate::snap::around(&e.app.corners(&what, 0.0).unwrap()).center();
    e.app.add_item(TrayItem::Prop(hat.clone()), Some((middle.x, middle.y)));
    let worn = e.app.scene().actor(&id).unwrap().worn.clone().expect("worn");
    assert!(worn.starts_with("domo."), "{worn}");
    // The menu names it, though it is not of the character's theme.
    e.app.selected = what;
    e.app.panel_tab = PanelTab::Actions;
    (0..3).for_each(|_| e.step(vec![]));
    assert!(e.find_text(&crate::app::truncate(&hat.name, 20)).is_some(), "the headgear menu shows {}", hat.name);
}

/// A new video is made in the theme the tray shows.
#[test]
fn a_new_video_uses_the_theme_shown() {
    let Some(mut e) = Editor::new() else { return };
    e.app.load_theme("custom");
    e.app.show_theme("anime");
    e.app.run_pending(Pending::New, &e.ctx.clone());
    assert_eq!(e.app.project.theme_id, "anime");
    assert_eq!(e.app.catalog.id, "anime");
    assert_eq!(e.app.shelf.id, "anime");
    let props = &e.app.shelf.props;
    assert!(props.iter().all(|p| !p.id.starts_with("anime.")), "at home, names are plain");
}


/// Somebody from another theme who walks at the end of a scene stands in
/// the next, in their own theme's standing.
#[test]
fn a_walker_from_another_theme_stands_in_the_next_scene() {
    let Some(mut e) = Editor::new() else { return };
    e.app.load_theme("custom");
    e.app.show_theme("anime");
    let shelf = e.app.shelf.clone();
    let shape = shelf.bodyshapes.first().unwrap().clone();
    let Some(walk) = shelf.actions_for(Some(&shape.id)).into_iter().find(|a| a.is_motion) else { return };
    let character = Character::from_bodyshape(&shelf, &shape, "walker", "Walker");
    e.app.add_item(TrayItem::Character(Box::new(character)), None);
    let id = e.app.scene().actors.last().unwrap().id.clone();
    e.app.scene_mut().actor_mut(&id).unwrap().cues[0].action_id = walk.id.clone();
    e.app.add_scene(0, AddScene::Continue);
    let next = &e.app.project.scenes[1];
    let rest = &next.actors.iter().find(|a| a.id == id).unwrap().cues[0].action_id;
    assert_eq!(*rest, shape.default_action);
}

/// The ENTER/EXIT tab gives a character an enter or exit effect.
#[test]
fn enter_and_exit_effects_are_chosen_in_the_panel() {
    use zapper_core::TransitionKind;
    let Some(mut e) = Editor::new() else { return };
    let Some(id) = e.put_character() else { return };
    e.app.selected = Selection::Actor(id.clone());
    e.app.panel_tab = PanelTab::Moves;
    (0..3).for_each(|_| e.step(vec![]));
    assert!(e.find_text("Enter effect").is_some() && e.find_text("Exit effect").is_some());
    let menus = e.find_all_text("None");
    assert_eq!(menus.len(), 2, "one menu for entering, one for leaving");
    let enter = menus.iter().copied().min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    e.click(enter);
    let item = e.find_text("Iris circle").expect("the kinds are offered");
    e.click(item);
    let actor = e.app.scene().actor(&id).unwrap().clone();
    assert_eq!(actor.enter.map(|t| (t.kind, t.duration)), Some((TransitionKind::IrisCircle, 1.0)));
    assert_eq!(actor.exit, None);
    (0..2).for_each(|_| e.step(vec![]));
    assert!(e.find_text("Iris circle").is_some(), "the menu names it");

    // Saved with the video, and undone.
    let saved = serde_json::to_string(&e.app.project).unwrap();
    assert!(saved.contains("iris_circle"));
    e.app.history.commit(&e.app.project);
    e.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(e.app.scene().actor(&id).unwrap().enter, None);
}
