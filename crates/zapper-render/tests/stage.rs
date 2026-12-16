//! Rendering checks against the real classic assets. They pass without doing
//! anything when no asset store is installed.

use std::sync::Arc;

use zapper_assets::catalog::CatalogCache;
use zapper_assets::store::AssetStore;
use zapper_core::{
    Actor, Bubble, Character, EffectObject, Project, Scene, SceneBackground,
    SpeechCue, ThemeCatalog,
};
use zapper_render::{BackdropSpot, StageObject, StageRenderer};

fn setup(theme: &str) -> Option<(Arc<ThemeCatalog>, StageRenderer)> {
    let store = AssetStore::require_default().ok()?;
    let catalog = CatalogCache::new(store.clone()).get(theme).ok()?;
    Some((catalog.clone(), StageRenderer::new(store, catalog)))
}

fn project(theme: &str, scenes: Vec<Scene>) -> Project {
    Project {
        theme_id: theme.into(),
        width: 550,
        height: 360,
        scenes,
        ..Default::default()
    }
}

fn ben(catalog: &ThemeCatalog, action: &str, flip: bool) -> (Project, Actor) {
    let pb = catalog.prebuilt("ben10_char").expect("Ben 10 is in the catalog");
    let ch = Character::from_prebuilt(catalog, pb, "ben", "Ben");
    let mut actor = Actor::new(&ch, 1);
    (actor.x, actor.y, actor.flip) = (275.0, 330.0, flip);
    actor.cues[0].action_id = action.into();
    let mut p = project(
        "ben10",
        vec![Scene {
            actors: vec![actor.clone()],
            ..Default::default()
        }],
    );
    p.cast = vec![ch];
    (p, actor)
}

/// Imported scenes have a background file but no catalog id.
#[test]
fn imported_backgrounds_are_not_mixed_up() {
    let Some((catalog, mut renderer)) = setup("custom") else {
        return;
    };
    let scenes = catalog
        .backgrounds
        .iter()
        .filter(|b| b.composite.is_none())
        .take(2)
        .map(|b| Scene {
            duration: 1.0,
            background: Some(SceneBackground {
                file: Some(b.file.clone()),
                ..Default::default()
            }),
            ..Default::default()
        })
        .collect();
    let p = project("custom", scenes);
    let first = renderer.render_project(&p, 0.5, 275, 180);
    let second = renderer.render_project(&p, 1.5, 275, 180);
    assert!(first.data() != second.data(), "both scenes show the same background");
}

/// The animation of ready-made characters is nested one level down.
#[test]
fn ready_made_characters_move() {
    let Some((catalog, mut renderer)) = setup("ben10") else {
        return;
    };
    let (p, _) = ben(&catalog, "walk", false);
    let a = renderer.render_project(&p, 0.0, 275, 180);
    let b = renderer.render_project(&p, 0.3, 275, 180);
    assert!(a.data() != b.data(), "Ben is frozen");
}

/// Both facings used to be drawn on top of each other.
#[test]
fn only_one_facing_is_drawn() {
    let Some((catalog, mut renderer)) = setup("ben10") else {
        return;
    };
    let mut ink = |flip| {
        let (p, _) = ben(&catalog, "standing", flip);
        let px = renderer.render_project(&p, 0.0, 550, 360);
        px.pixels().iter().filter(|p| p.red() < 250).count() as f32
    };
    let (left, right) = (ink(false), ink(true));
    assert!(left > 1000.0);
    assert!((left / right - 1.0).abs() < 0.15, "{left} vs {right}");
}

#[test]
fn bounds_match_the_drawn_pixels_under_a_camera() {
    let Some((catalog, mut renderer)) = setup("ben10") else {
        return;
    };
    let (mut p, actor) = ben(&catalog, "standing", true);
    p.scenes[0].camera.zoom = 0.8;
    p.scenes[0].camera.x = 60.0;
    let b = renderer
        .object_bounds(&p, &p.scenes[0], StageObject::Actor(&actor), 0.0)
        .unwrap();
    let px = renderer.render_project(&p, 0.0, 550, 360);
    let mut seen = [550.0_f32, 360.0, 0.0, 0.0];
    for (i, c) in px.pixels().iter().enumerate() {
        if c.red() < 200 {
            let (x, y) = ((i % 550) as f32, (i / 550) as f32);
            seen = [seen[0].min(x), seen[1].min(y), seen[2].max(x), seen[3].max(y)];
        }
    }
    for (a, b) in seen.iter().zip(b) {
        assert!((a - b).abs() < 8.0, "drawn {seen:?}, measured {b:?}");
    }
}

#[test]
fn no_black_line_when_the_shape_fits() {
    let Some((_, mut renderer)) = setup("custom") else {
        return;
    };
    let mut p = project("custom", vec![Scene::default()]);
    p.height = 310;
    let px = renderer.render_project(&p, 0.0, 1278, 720);
    assert!(px.pixels().iter().all(|p| p.red() == 255));
}

/// The chain-link fence is a small repeating picture, see-through between links.
#[test]
fn repeating_picture_fills_are_tiled() {
    let Some((catalog, mut renderer)) = setup("custom") else {
        return;
    };
    let bg = catalog
        .backgrounds
        .iter()
        .find(|b| b.id == "army_camp_close_bg.swf")
        .expect("the army camp is in the catalog");
    let p = project(
        "custom",
        vec![Scene {
            background: Some(SceneBackground {
                asset_id: bg.id.clone(),
                file: Some(bg.file.clone()),
                ..Default::default()
            }),
            ..Default::default()
        }],
    );
    let px = renderer.render_project(&p, 0.0, 1100, 720);
    // A patch inside one fence panel.
    let patch = (240..280).flat_map(|y| (500..600).map(move |x| (x, y)));
    let dark = patch
        .filter(|&(x, y)| px.pixel(x, y).unwrap().red() < 40)
        .count();
    assert!(dark < 2000, "{dark} of 4000 pixels are black");
}

fn with_effect(id: &str, start: f32) -> Project {
    let effect = EffectObject {
        id: "fx".into(),
        asset_id: id.into(),
        name: id.into(),
        x: 0.0,
        y: 0.0,
        scale: 1.0,
        rotation: 0.0,
        opacity: 1.0,
        layer: 1,
        start,
        duration: 20.0,
        hidden: false,
        locked: false,
        inside_camera: false,
    };
    project(
        "custom",
        vec![Scene {
            duration: 30.0,
            effects: vec![effect],
            ..Default::default()
        }],
    )
}

#[test]
fn fades_play_once_from_their_own_start() {
    let Some((_, mut renderer)) = setup("custom") else {
        return;
    };
    let mut light = |p: &Project, t: f32| {
        let px = renderer.render_project(p, t, 110, 72);
        px.pixel(55, 36).unwrap().red()
    };
    // Fade out: the white stage turns black over two seconds and stays black.
    let p = with_effect("common.fade_out.swf", 5.0);
    assert!(light(&p, 5.0) > 200, "starts clear: {}", light(&p, 5.0));
    assert!(light(&p, 7.2) < 30, "ends black: {}", light(&p, 7.2));
    assert!(light(&p, 8.0) < 30, "stays black: {}", light(&p, 8.0));
}

#[test]
fn bubbles_look_the_same_at_every_size() {
    let Some((_, mut renderer)) = setup("custom") else {
        return;
    };
    let mut bubble = Bubble {
        x: 100.0,
        y: 60.0,
        w: 200.0,
        h: 90.0,
        duration: 8.0,
        tail_x: 0.0,
        tail_y: 40.0,
        ..Default::default()
    };
    bubble.text.clear();
    let scene = Scene {
        bubbles: vec![bubble],
        ..Default::default()
    };
    let p = project("custom", vec![scene]);
    let mut ink = |scale: u32| {
        let px = renderer.render_project(&p, 0.0, 550 * scale, 360 * scale);
        // Total darkness, so soft edges count for what they are.
        let dark: f32 = px.pixels().iter().map(|p| 1.0 - p.red() as f32 / 255.0).sum();
        // The bubble and its tail are one shape, with no line between them.
        let seam = px.pixel(199 * scale, 148 * scale).unwrap().red();
        assert!(seam > 200, "line across the tail at {scale}x: {seam}");
        dark / (scale * scale) as f32
    };
    let (small, large) = (ink(1), ink(3));
    assert!((large / small - 1.0).abs() < 0.05, "{small} vs {large}");
}

/// Imported characters have a fixed expression. While they speak, it stays and
/// only the mouth changes.
#[test]
fn a_chosen_expression_still_talks() {
    let Some((catalog, mut renderer)) = setup("custom") else {
        return;
    };
    let shape = &catalog.bodyshapes[0];
    let ch = Character::from_bodyshape(&catalog, shape, "adam", "Adam");
    let mut actor = Actor::new(&ch, 1);
    (actor.x, actor.y) = (275.0, 330.0);
    actor.cues[0].facial_id = Some("head_angry".into());
    let mut p = project("custom", vec![Scene::default()]);
    p.cast = vec![ch];
    p.scenes[0].actors = vec![actor];
    p.scenes[0].actors[0].speech = vec![SpeechCue {
        time: 0.0,
        duration: 2.0,
        text: "Hello".into(),
        show_bubble: false,
        volume: 1.0,
        ..Default::default()
    }];
    let mut changed = 0;
    for i in 0..20 {
        let t = i as f32 / 10.0;
        let a = renderer.render_project(&p, t, 550, 360);
        p.scenes[0].actors[0].speech[0].time = 60.0;
        let b = renderer.render_project(&p, t, 550, 360);
        p.scenes[0].actors[0].speech[0].time = 0.0;
        let rows: Vec<usize> = (0..550 * 360)
            .filter(|i| a.pixels()[*i] != b.pixels()[*i])
            .map(|i| i / 550)
            .collect();
        if let (Some(top), Some(bottom)) = (rows.first(), rows.last()) {
            changed += 1;
            assert!(bottom - top < 40, "more than the mouth changed: {top}-{bottom}");
        }
    }
    assert!(changed > 10, "the mouth only moved in {changed} of 20 frames");
    let after = renderer.render_project(&p, 3.0, 550, 360);
    p.scenes[0].actors[0].speech.clear();
    let quiet = renderer.render_project(&p, 3.0, 550, 360);
    assert!(after.data() == quiet.data(), "still talking after the line ended");
}

/// Somebody from the newer themes, alone on an empty stage.
fn newcomer(theme: &str) -> Option<(Project, StageRenderer)> {
    let (catalog, renderer) = setup(theme)?;
    let shape = catalog.bodyshapes.first()?;
    let ch = Character::from_bodyshape(&catalog, shape, "c", "C");
    let mut actor = Actor::new(&ch, 1);
    (actor.x, actor.y) = (275.0, 330.0);
    let scene = Scene { actors: vec![actor], ..Default::default() };
    let mut p = project(theme, vec![scene]);
    p.cast = vec![ch];
    Some((p, renderer))
}

fn inked(p: &Project, r: &mut StageRenderer) -> usize {
    let picture = r.render_scene(p, &p.scenes[0], 0.0, 550, 360);
    picture.pixels().iter().filter(|c| c.red() < 250 || c.green() < 250 || c.blue() < 250).count()
}

#[test]
fn newer_characters_have_a_body_even_in_old_projects() {
    for theme in ["action", "anime", "ninja"] {
        let Some((mut p, mut r)) = newcomer(theme) else { return };
        let dressed = inked(&p, &mut r);
        assert!(dressed > 3000, "{theme}: {dressed}");
        p.cast[0].parts.retain(|k, _| !k.starts_with("Go") && k != "freeaction");
        assert_eq!(inked(&p, &mut r), dressed, "{theme}");
    }
}

#[test]
fn looking_at_the_camera_changes_only_the_face() {
    for theme in ["custom", "action"] {
        let Some((mut p, mut r)) = newcomer(theme) else { return };
        let away = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
        p.scenes[0].actors[0].look_at_camera = true;
        let at_us = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
        let changed = away.pixels().iter().zip(at_us.pixels()).filter(|(a, b)| a != b).count();
        assert!((20..6000).contains(&changed), "{theme}: {changed} pixels");
    }
}

/// Drawings in a backdrop can be moved and taken out, and are found by pointing.
#[test]
fn drawings_in_a_backdrop_come_apart() {
    let Some((catalog, mut r)) = setup("retro") else { return };
    let entry = catalog.backgrounds.iter().find(|b| b.file == "bar.swf").expect("the bar");
    let bg = SceneBackground::from_entry(entry);
    let mut p = project("retro", vec![Scene { background: Some(bg), ..Default::default() }]);
    let at = (60.0, 225.0);
    let Some(BackdropSpot::Part(depth)) = r.backdrop_at(&p, &p.scenes[0], at, 0.0) else {
        panic!("the bar counter is a drawing of its own");
    };
    let before = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    p.scenes[0].background.as_mut().unwrap().parts.insert(depth, Default::default());
    let same = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    assert!(before.data() == same.data(), "an untouched drawing stays as it was");
    p.scenes[0].background.as_mut().unwrap().parts.get_mut(&depth).unwrap().removed = true;
    let without = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    assert!(before.data() != without.data());
    assert_ne!(r.backdrop_at(&p, &p.scenes[0], at, 0.0), Some(BackdropSpot::Part(depth)));
}

fn faded(opacity: f32) -> Option<zapper_core::MotionPath> {
    let key = |t| zapper_core::MotionPoint { t, x: 275.0, y: 330.0, opacity, ..Default::default() };
    Some(zapper_core::MotionPath::new(vec![key(0.0), key(1.0)]))
}

/// Keyframes that fade a character or a prop out leave nothing on the stage.
#[test]
fn faded_keys_hide_characters_and_props() {
    let Some((catalog, mut renderer)) = setup("ben10") else {
        return;
    };
    let (mut p, _) = ben(&catalog, "stand", false);
    let empty = {
        let mut e = p.clone();
        e.scenes[0].actors.clear();
        renderer.render_project(&e, 0.5, 275, 180)
    };
    p.scenes[0].actors[0].motion = faded(0.0);
    let gone = renderer.render_project(&p, 0.5, 275, 180);
    assert!(gone.data() == empty.data(), "a faded character is still drawn");
    p.scenes[0].actors[0].motion = faded(1.0);
    let seen = renderer.render_project(&p, 0.5, 275, 180);
    assert!(seen.data() != empty.data(), "a visible character is missing");

    let entry = catalog.props.first().expect("a prop");
    let mut prop = zapper_core::PropObject::new(entry.id.clone(), entry.name.clone(), 2);
    prop.motion = faded(0.0);
    let mut q = p.clone();
    q.scenes[0].actors.clear();
    q.scenes[0].props.push(prop.clone());
    let gone = renderer.render_project(&q, 0.5, 275, 180);
    assert!(gone.data() == empty.data(), "a faded prop is still drawn");
    prop.motion = faded(1.0);
    q.scenes[0].props[0] = prop;
    let seen = renderer.render_project(&q, 0.5, 275, 180);
    assert!(seen.data() != empty.data(), "a visible prop is missing");
}

/// Box of the pixels that differ between two pictures: left, top, right, bottom.
fn changed_box(a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap) -> Option<(u32, u32, u32, u32)> {
    let w = a.width();
    let mut out: Option<(u32, u32, u32, u32)> = None;
    for (i, (p, q)) in a.pixels().iter().zip(b.pixels()).enumerate() {
        if p != q {
            let (x, y) = (i as u32 % w, i as u32 / w);
            out = Some(out.map_or((x, y, x, y), |(l, t, r, bo)| (l.min(x), t.min(y), r.max(x), bo.max(y))));
        }
    }
    out
}

/// Top of the drawn head of the first character, in stage units.
fn head_top(p: &Project, r: &mut StageRenderer) -> f32 {
    let body = |k: &str| k.starts_with("Go") || k.ends_with("_body");
    let anatomy = r.anatomy(p, &p.scenes[0].actors[0], 0.0).expect("a modular character");
    anatomy.parts.iter().filter(|(k, _)| !body(k)).map(|(_, b)| b[1]).fold(f32::MAX, f32::min)
}

/// A hat goes on top of the head, the way the original put its `theTop`
/// there, in front of the hair.
#[test]
fn a_worn_hat_sits_on_the_head() {
    let Some((mut p, mut r)) = newcomer("custom") else { return };
    let bare = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    let top = head_top(&p, &mut r);
    p.scenes[0].actors[0].worn = Some("cc_crown.swf".into());
    let crowned = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    let (l, t, rr, b) = changed_box(&bare, &crowned).expect("the crown is drawn");
    let (t, b) = (t as f32, b as f32);
    assert!(t < top - 5.0, "the crown sticks up above the head: crown {t}..{b}, head top {top}");
    assert!(b > top, "it touches the head: crown {t}..{b}, head top {top}");
    assert!(b < top + 60.0, "it is not on the face: crown {t}..{b}, head top {top}");
    let anatomy = r.anatomy(&p, &p.scenes[0].actors[0], 0.0).unwrap();
    let (nx, _) = anatomy.neck.apply(0.0, 0.0);
    assert!((l as f32) < nx + 20.0 && (rr as f32) > nx - 20.0, "over the head, not beside it");
    // Taking it off gives the same picture as before.
    p.scenes[0].actors[0].worn = None;
    assert!(r.render_scene(&p, &p.scenes[0], 0.0, 550, 360).data() == bare.data());
}

/// The original kept headgear at one size, whatever the size of the head,
/// and moved it to the new top of the head.
#[test]
fn a_hat_keeps_its_size_on_a_bigger_head() {
    let Some((mut p, mut r)) = newcomer("custom") else { return };
    let measure = |p: &mut Project, r: &mut StageRenderer| {
        p.scenes[0].actors[0].worn = None;
        let bare = r.render_scene(p, &p.scenes[0], 0.0, 550, 360);
        p.scenes[0].actors[0].worn = Some("cc_crown.swf".into());
        let hat = r.render_scene(p, &p.scenes[0], 0.0, 550, 360);
        changed_box(&bare, &hat).expect("the crown is drawn")
    };
    let small = measure(&mut p, &mut r);
    p.cast[0].figure.head = (1.4, 1.4);
    let big = measure(&mut p, &mut r);
    let width = |b: (u32, u32, u32, u32)| b.2 as i64 - b.0 as i64;
    assert!((width(small) - width(big)).abs() <= 3, "same size: {small:?} and {big:?}");
    assert!(big.1 + 5 < small.1, "higher on the bigger head: {small:?} and {big:?}");
}

/// Ready-made characters wear things too, on their own head.
#[test]
fn ready_made_characters_wear_hats() {
    let Some((catalog, mut r)) = setup("ben10") else { return };
    let (mut p, _) = ben(&catalog, "stand", false);
    let bare = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    p.scenes[0].actors[0].worn = Some("custom.cc_crown.swf".into());
    let crowned = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    let (_, t, _, b) = changed_box(&bare, &crowned).expect("the crown is drawn");
    // Ben stands with his feet at y 330; his head is in the top part.
    assert!(b < 250 && b > t + 5, "crown {t}..{b}");
}

/// A video of one theme shows characters from another as they look at home.
#[test]
fn characters_from_another_theme_look_the_same() {
    let Some((ben10, mut at_home)) = setup("ben10") else { return };
    let Some((_, mut abroad)) = setup("custom") else { return };
    let (mut p, _) = ben(&ben10, "stand", false);
    let home = at_home.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    p.theme_id = "custom".into();
    let away = abroad.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    assert!(changed_box(&tiny_skia::Pixmap::new(550, 360).unwrap(), &away).is_some(), "Ben is drawn");
    assert!(home.data() == away.data(), "Ben looks as in his own theme");

    // The same for a character made in the creator.
    let Some((mut p, mut anime)) = newcomer("anime") else { return };
    let home = anime.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    p.theme_id = "custom".into();
    let away = abroad.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    assert!(home.data() == away.data(), "the anime character looks as at home");
}

/// Props and backgrounds of another theme are named `theme.file`.
#[test]
fn props_and_backgrounds_from_another_theme_are_drawn() {
    let Some((_, mut r)) = setup("custom") else { return };
    let Some((anime, _)) = setup("anime") else { return };
    let Some(entry) = anime.backgrounds.iter().find(|b| b.file.ends_with(".swf")) else { return };
    let empty = project("custom", vec![Scene::default()]);
    let blank = r.render_scene(&empty, &empty.scenes[0], 0.0, 550, 360);
    let mut scene = Scene::default();
    scene.background = Some(SceneBackground {
        asset_id: format!("anime.{}", entry.id),
        name: entry.name.clone(),
        file: Some(format!("anime.{}", entry.file)),
        ..Default::default()
    });
    let p = project("custom", vec![scene]);
    let bg = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    assert!(changed_box(&blank, &bg).is_some(), "the anime backdrop is drawn");

    let Some(prop) = anime.props.iter().find(|p| p.id == "dining02_prop03.swf") else { return };
    let mut scene = Scene::default();
    let mut object = zapper_core::PropObject::new(format!("anime.{}", prop.id), prop.name.clone(), 1);
    (object.x, object.y) = (275.0, 180.0);
    scene.props.push(object);
    let p = project("custom", vec![scene]);
    let with = r.render_scene(&p, &p.scenes[0], 0.0, 550, 360);
    assert!(changed_box(&blank, &with).is_some(), "the anime prop is drawn");
}

/// Enter and exit effects: unseen at the start of entering, part seen in the
/// middle, and exactly as without the effect once it is over.
#[test]
fn enter_and_exit_effects_reveal_and_hide() {
    use zapper_core::{Edge, Transition, TransitionKind};
    let Some((mut p, mut r)) = newcomer("custom") else { return };
    p.scenes[0].duration = 4.0;
    let draw = |p: &Project, r: &mut StageRenderer, t: f32| {
        r.render_scene(p, &p.scenes[0], t, 550, 360);
        r.render_scene(p, &p.scenes[0], t, 550, 360)
    };
    let plain = draw(&p, &mut r, 2.0);
    let mut empty = p.clone();
    empty.scenes[0].actors.clear();
    let nothing = draw(&empty, &mut r, 2.0);
    let (x0, _, x1, _) = changed_box(&nothing, &plain).expect("the character is drawn");
    for kind in TransitionKind::ALL {
        let mut q = p.clone();
        q.scenes[0].actors[0].enter = Some(Transition::new(kind));
        q.scenes[0].actors[0].exit = Some(Transition { from: Edge::Left, ..Transition::new(kind) });
        assert!(draw(&q, &mut r, 0.0).data() == nothing.data(), "{kind:?} hides at first");
        let half = draw(&q, &mut r, 0.5);
        assert!(half.data() != nothing.data() && half.data() != plain.data(), "{kind:?} shows part halfway");
        assert!(draw(&q, &mut r, 2.0).data() == plain.data(), "{kind:?} is over");
        let leaving = draw(&q, &mut r, 3.5);
        assert!(leaving.data() != nothing.data() && leaving.data() != plain.data(), "{kind:?} leaves");
    }
    // A wipe from the left shows the left side first.
    let mut q = p.clone();
    q.scenes[0].actors[0].enter = Some(Transition { from: Edge::Left, ..Transition::new(TransitionKind::Wipe) });
    let (l, _, rr, _) = changed_box(&nothing, &draw(&q, &mut r, 0.5)).unwrap();
    assert!(l <= x0 + 1 && rr < x1 - 10 && rr > x0, "the left half: {l}..{rr} of {x0}..{x1}");
}

/// While a scene is being edited, everything is seen whole, so it can be
/// picked; the effects play in the preview and the video.
#[test]
fn effects_wait_for_the_preview() {
    use zapper_core::{Transition, TransitionKind};
    let Some((mut p, mut r)) = newcomer("custom") else { return };
    let view = zapper_render::StageView { editing: true, ..Default::default() };
    let draw = |p: &Project, r: &mut StageRenderer| {
        r.render_view(p, &p.scenes[0], 0.0, 550, 360, view);
        r.render_view(p, &p.scenes[0], 0.0, 550, 360, view)
    };
    let plain = draw(&p, &mut r);
    p.scenes[0].actors[0].enter = Some(Transition::new(TransitionKind::Fade));
    assert!(draw(&p, &mut r).data() == plain.data());
}
