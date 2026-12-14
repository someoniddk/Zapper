//! Import archived GoAnimate movies (ZIP + film XML) into Zapper projects.
//!
//! Archived projects are ordinary ZIPs containing `movie.xml` (the film),
//! `ugc.char.<id>.xml` character definitions, theme metadata, and the bundled
//! assets the movie references. Assets are extracted into a store-like
//! `theme/kind/name` layout so [`crate::store::AssetStore::with_extra_root`]
//! can resolve them without touching the main store.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use zapper_core::{Character, CharacterKind, Figure, PartChoice, Project};

use crate::swf_import::extract_sound;
use crate::xml::{parse_xml, XmlNode};
use crate::zip::ZipArchive;

pub mod film;

pub use crate::voices::map_legacy_voice;

/// Frames per second used by the classic studio timeline.
pub const LEGACY_FPS: f32 = 24.0;

pub struct ImportedMovie {
    pub project: Project,
    /// Extracted asset root; layer it onto the store with `with_extra_root`.
    pub assets_dir: PathBuf,
    pub warnings: Vec<String>,
}

/// Import a legacy movie archive, extracting its assets into `dest_dir`.
pub fn import_zip(zip_path: &Path, dest_dir: &Path) -> Result<ImportedMovie> {
    let zip = ZipArchive::open(zip_path)
        .with_context(|| format!("opening {}", zip_path.display()))?;
    import_archive(&zip, dest_dir)
}

pub fn import_archive(zip: &ZipArchive, dest_dir: &Path) -> Result<ImportedMovie> {
    let film_src = zip
        .read_name("movie.xml")?
        .context("this ZIP is not a saved movie (there is no movie.xml inside)")?;
    let film = parse_xml(&String::from_utf8_lossy(&film_src))?;
    if film.name != "film" {
        anyhow::bail!("movie.xml root is <{}>, expected <film>", film.name);
    }

    let mut warnings = Vec::new();
    std::fs::create_dir_all(dest_dir)
        .with_context(|| format!("creating {}", dest_dir.display()))?;
    extract_assets(zip, dest_dir, &mut warnings)?;

    // Character names and default facing live in ugc.xml; definitions in
    // ugc.char.<id>.xml.
    let mut names = BTreeMap::new();
    let mut facings = BTreeMap::new();
    if let Ok(Some(data)) = zip.read_name("ugc.xml") {
        if let Ok(root) = parse_xml(&String::from_utf8_lossy(&data)) {
            for c in root.children_named("char") {
                if let Some(id) = c.attr("id") {
                    if let Some(name) = c.attr("name") {
                        names.insert(id.to_string(), name.to_string());
                    }
                    facings.insert(id.to_string(), c.attr("facing") != Some("right"));
                }
            }
        }
    }

    let theme_id = theme_from_film(&film, zip);
    let mut cast = Vec::new();
    let mut char_by_ugc = BTreeMap::new();
    for entry in zip.entries() {
        let name = entry.name.as_str();
        let Some(rest) = name.strip_prefix("ugc.char.") else {
            continue;
        };
        let Some(ugc_id) = rest.strip_suffix(".xml") else {
            continue;
        };
        let node = zip
            .read(entry)
            .and_then(|data| parse_xml(&String::from_utf8_lossy(&data)));
        let node = match node {
            Ok(node) => node,
            Err(e) => {
                warnings.push(format!("could not read {name}: {e}"));
                continue;
            }
        };
        let id = format!("char_{ugc_id}");
        let display = names
            .get(ugc_id)
            .filter(|n| !n.trim().is_empty() && *n != "Untitled")
            .cloned()
            .unwrap_or_else(|| format!("Character {}", cast.len() + 1));
        cast.push(character_from_cc_char(&node, id.clone(), display, &theme_id));
        let faces_left = facings.get(ugc_id).copied().unwrap_or(true);
        char_by_ugc.insert(ugc_id.to_string(), (id, faces_left));
    }

    let project = film::project_from_film(&film, &cast, &char_by_ugc, &theme_id, &mut warnings)?;
    Ok(ImportedMovie {
        project,
        assets_dir: dest_dir.to_path_buf(),
        warnings,
    })
}

/// Pick the project theme: the first non-common/non-ugc theme in themelist.xml
/// that the film actually uses, defaulting to `custom`.
fn theme_from_film(film: &XmlNode, zip: &ZipArchive) -> String {
    if let Ok(Some(data)) = zip.read_name("themelist.xml") {
        if let Ok(root) = parse_xml(&String::from_utf8_lossy(&data)) {
            for t in root.children_named("theme") {
                let id = t.text_trim();
                if !id.is_empty() && id != "common" && id != "ugc" {
                    return id.to_string();
                }
            }
        }
    }
    let _ = film;
    "custom".to_string()
}

fn extract_assets(zip: &ZipArchive, dest: &Path, warnings: &mut Vec<String>) -> Result<()> {
    for entry in zip.entries() {
        let name = entry.name.as_str();
        if name.contains("..") || name.starts_with('/') {
            warnings.push(format!("skipped suspicious archive entry {name}"));
            continue;
        }
        // One damaged file must not stop the rest of the movie from loading.
        let data = match zip.read(entry) {
            Ok(data) => data,
            Err(e) => {
                warnings.push(format!("could not read {name}: {e}"));
                continue;
            }
        };
        let lower = name.to_ascii_lowercase();
        if let (Some(parent), true) = (dest.join(name).parent(), name.contains('/')) {
            std::fs::create_dir_all(parent)?;
        }
        if lower.ends_with(".xml") {
            std::fs::write(dest.join(name), &data)?;
            continue;
        }
        let mut seg = name.splitn(3, '.');
        let theme = seg.next().unwrap_or("");
        let kind = seg.next().unwrap_or("");
        let rest = seg.next().unwrap_or("");
        let kind_dir = match kind {
            "bg" | "prop" | "sound" | "effect" | "bubble" | "char" => kind,
            _ => "",
        };
        if theme.is_empty() || kind_dir.is_empty() || rest.is_empty() {
            std::fs::write(dest.join(name), &data)?;
            continue;
        }
        // Multi-state props nest: `msp_door.door_close.swf` -> folder/file.
        let rel = if rest.split('.').count() >= 3 {
            match rest.split_once('.') {
                Some((folder, file)) => Path::new(theme)
                    .join(kind_dir)
                    .join(folder)
                    .join(file),
                None => Path::new(theme).join(kind_dir).join(rest),
            }
        } else {
            Path::new(theme).join(kind_dir).join(rest)
        };
        let path = dest.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if kind == "sound" && lower.ends_with(".swf") {
            match extract_sound(&data) {
                Ok(Some(sound)) => {
                    let mp3 = path.with_extension(sound.extension);
                    std::fs::write(&mp3, &sound.data)?;
                }
                Ok(None) => std::fs::write(&path, &data)?,
                Err(e) => {
                    warnings.push(format!("could not extract audio from {name}: {e}"));
                    std::fs::write(&path, &data)?;
                }
            }
        } else {
            std::fs::write(&path, &data)?;
        }
    }
    Ok(())
}

/// Convert a `<cc_char>` definition into a modular Zapper character.
pub fn character_from_cc_char(
    node: &XmlNode,
    id: String,
    name: String,
    theme_id: &str,
) -> Character {
    let design = CharacterDesign::read(node);
    Character {
        id,
        name,
        theme_id: theme_id.to_string(),
        kind: CharacterKind::Modular,
        bodyshape: design.bodyshape,
        colors: design.colors,
        parts: design.parts,
        figure: design.figure,
        prebuilt_id: None,
        thumb: None,
    }
}

/// What a `<cc_char>` or a theme's `<default_char>` says about a character.
#[derive(Default)]
pub(crate) struct CharacterDesign {
    pub bodyshape: String,
    pub colors: BTreeMap<String, String>,
    pub parts: BTreeMap<String, PartChoice>,
    pub figure: Figure,
}

impl CharacterDesign {
    pub fn read(node: &XmlNode) -> Self {
        let mut out = Self::default();
        // Face decorations are named, as there can be several.
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        // Clothes of the newer themes are listed as libraries.
        for c in node.children_named("component").chain(node.children_named("library")) {
            let ty = c.attr("type").unwrap_or("");
            let cid = c.attr("component_id").unwrap_or("");
            if ty.is_empty() || cid.is_empty() {
                continue;
            }
            if ty == "bodyshape" {
                out.bodyshape = cid.to_string();
                continue;
            }
            let num = |a: &str, d: f32| {
                c.attr(a)
                    .and_then(|s| s.parse().ok())
                    .filter(|v: &f32| v.is_finite())
                    .unwrap_or(d)
            };
            let mut key = ty.to_string();
            if ty == "facedecoration" {
                let name = c.attr("id").map_or_else(|| names.len().to_string(), str::to_string);
                key = format!("{ty}_{name}");
                names.insert(name, key.clone());
            }
            let part = PartChoice {
                id: cid.to_string(),
                state: "default".to_string(),
                x: num("x", 0.0),
                y: num("y", 0.0),
                scale_x: num("xscale", 1.0),
                scale_y: num("yscale", 1.0),
                rotation: num("rotation", 0.0),
                offset: num("offset", 0.0),
                colors: BTreeMap::new(),
            };
            out.parts.insert(key, part);
        }
        for c in node.children_named("color") {
            let (Some(role), Some(hex)) = (c.attr("r"), legacy_color(c.text_trim())) else {
                continue;
            };
            match c.attr("targetComponent").filter(|t| !t.is_empty()) {
                None => {
                    out.colors.insert(role.to_string(), hex);
                }
                Some(target) => {
                    let part = names.get(target).and_then(|key| out.parts.get_mut(key));
                    if let Some(part) = part {
                        part.colors.insert(role.to_string(), hex);
                    }
                }
            }
        }
        let pair = |a: &str, b: &str| {
            let num = |k: &str| node.attr(k).and_then(|s| s.parse().ok());
            let (a, b): (Option<f32>, Option<f32>) = (num(a), num(b));
            a.zip(b).filter(|(a, b)| a.is_finite() && b.is_finite())
        };
        let size = |a, b| pair(a, b).filter(|(a, b)| *a > 0.0 && *b > 0.0);
        out.figure = Figure {
            body: size("xscale", "yscale").unwrap_or((1.0, 1.0)),
            head: size("hxscale", "hyscale").unwrap_or((1.0, 1.0)),
            head_at: pair("headdx", "headdy").unwrap_or((0.0, 0.0)),
        };
        out
    }
}

/// Parse a legacy color: `0x996633`, `#996633`, or decimal `13538451`.
pub fn legacy_color(s: &str) -> Option<String> {
    let s = s.trim();
    let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"));
    if let Some(h) = hex {
        let v = u32::from_str_radix(h, 16).ok()?;
        return Some(format!("#{:06X}", v & 0xFFFFFF));
    }
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        return Some(format!("#{:06X}", v & 0xFFFFFF));
    }
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        let v: u32 = s.parse().ok()?;
        return Some(format!("#{:06X}", v & 0xFFFFFF));
    }
    None
}

/// Comma-separated legacy value list (`"147.6,463.2"`).
pub fn nums(s: &str) -> Vec<f32> {
    s.split(',')
        .filter_map(|p| p.trim().parse().ok())
        .collect()
}

pub fn num_at(values: &[f32], i: usize, default: f32) -> f32 {
    values.get(i).copied().unwrap_or_else(|| {
        values.last().copied().unwrap_or(default)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_colors() {
        assert_eq!(legacy_color("0x996633").as_deref(), Some("#996633"));
        assert_eq!(legacy_color("13538451").as_deref(), Some("#CE9493"));
        assert_eq!(legacy_color("#FFFFFF").as_deref(), Some("#FFFFFF"));
        assert_eq!(legacy_color("nope"), None);
    }

    #[test]
    fn parses_value_lists() {
        assert_eq!(nums("147.6,463.2"), vec![147.6, 463.2]);
        assert_eq!(num_at(&[1.0, 2.0], 5, 0.0), 2.0);
        assert_eq!(num_at(&[], 0, 9.0), 9.0);
    }

    /// Build an uncompressed ZIP.
    fn zip(files: &[(&str, &[u8])], corrupt: &str) -> Vec<u8> {
        let (mut out, mut dir) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let offset = out.len() as u32;
            // Method 99 is unsupported, standing in for a damaged entry.
            let method: u16 = if *name == corrupt { 99 } else { 0 };
            let len = (data.len() as u32).to_le_bytes();
            let mut common = Vec::new();
            common.extend(20u16.to_le_bytes());
            common.extend([0, 0]);
            common.extend(method.to_le_bytes());
            common.extend([0; 8]);
            common.extend(len);
            common.extend(len);
            common.extend((name.len() as u16).to_le_bytes());
            common.extend([0, 0]);
            out.extend(b"PK\x03\x04");
            out.extend(&common);
            out.extend(name.as_bytes());
            out.extend(*data);
            dir.extend(b"PK\x01\x02\x14\x00");
            dir.extend(&common);
            dir.extend([0; 10]);
            dir.extend(offset.to_le_bytes());
            dir.extend(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend(&dir);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([(files.len() as u16).to_le_bytes(); 2].concat());
        out.extend((dir.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn damaged_files_and_folders_do_not_stop_an_import() {
        let film = br#"<film><scene id="S" adelay="48"><prop id="P"><file>custom.ball.swf</file></prop></scene></film>"#;
        let data = zip(
            &[
                ("my movie/", b""),
                ("my movie/movie.xml", film),
                ("my movie/custom.prop.ball.swf", b"broken"),
                ("my movie/custom.prop.hat.swf", b"fine"),
            ],
            "my movie/custom.prop.ball.swf",
        );
        let dest = std::env::temp_dir().join(format!("zapper-import-test-{}", std::process::id()));
        let movie = import_archive(&ZipArchive::from_bytes(data).unwrap(), &dest).unwrap();
        let hat = dest.join("custom/prop/hat.swf").is_file();
        let _ = std::fs::remove_dir_all(&dest);
        assert_eq!(movie.project.scenes.len(), 1);
        assert!(hat, "undamaged files are still extracted");
        assert!(movie.warnings.iter().any(|w| w.contains("ball.swf")), "{:?}", movie.warnings);
    }
}
