//! Locating the legacy asset store and resolving theme files.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use zapper_core::AssetKind;

use crate::decrypt::decrypt_asset_owned;

fn kind_dir(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Background => "bg",
        AssetKind::Prop => "prop",
        AssetKind::Sound => "sound",
        AssetKind::Bubble => "bubble",
        AssetKind::Effect => "effect",
        AssetKind::Character => "char",
    }
}

/// Try the theme/kind/name layout, then the multi-state nested layout used by
/// props such as `msp_road01_road03.swf`.
fn asset_in_root(
    root: &Path,
    current_theme: &str,
    theme: &str,
    kind_dir: &str,
    name: &str,
    raw_file: &str,
) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if !theme.is_empty() && !name.is_empty() {
        candidates.push(root.join(theme).join(kind_dir).join(name));
        if let Some((folder, rest)) = name.split_once('.') {
            candidates.push(root.join(theme).join(kind_dir).join(folder).join(rest));
        }
    }
    if !current_theme.is_empty() {
        candidates.push(root.join(current_theme).join(kind_dir).join(raw_file));
        if let Some((folder, rest)) = raw_file.split_once('.') {
            candidates.push(root.join(current_theme).join(kind_dir).join(folder).join(rest));
        }
    }
    candidates.push(root.join("common").join(kind_dir).join(raw_file));
    if let Some((folder, rest)) = raw_file.split_once('.') {
        candidates.push(root.join("common").join(kind_dir).join(folder).join(rest));
    }
    candidates.into_iter().find(|p| p.is_file())
}

#[derive(Clone, Debug)]
pub struct AssetStore {    root: PathBuf,
    /// Extra store-like roots layered on top of the main store. Imported
    /// legacy archives extract their bundled assets into one of these.
    extra_roots: Vec<PathBuf>,
}

impl AssetStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        if !root.is_dir() {
            anyhow::bail!("asset store does not exist: {}", root.display());
        }
        let store = Self {
            root,
            extra_roots: Vec::new(),
        };
        if !store.root.join("cc_store").is_dir() && !store.root.join("themelist.xml").is_file() {
            anyhow::bail!(
                "{} does not look like a Wrapper: Offline store (missing cc_store/themelist.xml)",
                store.root.display()
            );
        }
        Ok(store)
    }

    pub fn with_extra_root(&self, root: impl Into<PathBuf>) -> Self {
        let mut store = self.clone();
        let root = root.into();
        if !store.extra_roots.contains(&root) {
            store.extra_roots.push(root);
        }
        store
    }

    pub fn extra_roots(&self) -> &[PathBuf] {
        &self.extra_roots
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn default_root() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("ZAPPER_ASSETS") {
            let p = PathBuf::from(p);
            if p.is_dir() {
                return Some(p);
            }
        }
        let mut candidates = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            candidates.push(
                home.join("AI/Zapper/wrapper-offline-main/resources/static/store/3a981f5cb2739137"),
            );
            candidates.push(
                home.join("AI/Zapper/wrapper-offline-main/resources/static/store"),
            );
            candidates.push(home.join("wrapper-offline-main/resources/static/store/3a981f5cb2739137"));
            candidates.push(home.join("wrapper-offline-main/resources/static/store"));
            candidates.push(home.join("Zapper/assets/store"));
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("assets/store"));
            candidates.push(cwd.join("resources/static/store/3a981f5cb2739137"));
            candidates.push(cwd.join("resources/static/store"));
        }
        candidates.into_iter().find(|p| {
            p.join("cc_store").is_dir() || p.join("themelist.xml").is_file()
        })
    }

    pub fn require_default() -> Result<Self> {
        let root = Self::default_root().context(
            "no Wrapper: Offline asset store found. Set ZAPPER_ASSETS or choose a store in Settings.",
        )?;
        Self::open(root)
    }

    pub fn app_data_dir() -> PathBuf {
        if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
            PathBuf::from(x).join("zapper")
        } else if let Some(h) = std::env::var_os("HOME") {
            PathBuf::from(h).join(".local/share/zapper")
        } else {
            PathBuf::from("zapper-data")
        }
    }

    pub fn cache_dir() -> PathBuf {
        if let Some(x) = std::env::var_os("XDG_CACHE_HOME") {
            PathBuf::from(x).join("zapper")
        } else if let Some(h) = std::env::var_os("HOME") {
            PathBuf::from(h).join(".cache/zapper")
        } else {
            PathBuf::from("zapper-cache")
        }
    }

    pub fn theme_dir(&self, theme: &str) -> PathBuf {
        self.root.join(theme)
    }

    pub fn cc_dir(&self, cc_theme: &str) -> PathBuf {
        self.root.join("cc_store").join(cc_theme)
    }

    pub fn theme_xml(&self, theme: &str) -> PathBuf {
        self.theme_dir(theme).join("theme.xml")
    }

    pub fn cc_theme_xml(&self, cc_theme: &str) -> PathBuf {
        self.cc_dir(cc_theme).join("cc_theme.xml")
    }

    pub fn has_theme(&self, theme: &str) -> bool {
        self.theme_xml(theme).is_file()
    }

    pub fn read_bytes(&self, path: &Path) -> Result<Vec<u8>> {
        let data = std::fs::read(path)
            .with_context(|| format!("reading asset {}", path.display()))?;
        decrypt_asset_owned(&data)
            .with_context(|| format!("decrypting asset {}", path.display()))
    }

    pub fn read_xml(&self, path: &Path) -> Result<String> {
        let data = self.read_bytes(path)?;
        // Theme XML can have a UTF-8 BOM.
        let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&data);
        String::from_utf8(data.to_vec())
            .with_context(|| format!("asset is not UTF-8 XML: {}", path.display()))
    }

    /// Resolve `theme.file.swf` references from theme.xml.
    /// The prefix before the first dot is the owning theme, e.g.
    /// `common.court_judge.swf` -> `<root>/common/prop/court_judge.swf`.
    pub fn resolve_theme_asset(
        &self,
        current_theme: &str,
        kind: AssetKind,
        file: &str,
    ) -> Option<PathBuf> {
        let kind_dir = kind_dir(kind);
        let mut parts = file.splitn(2, '.');
        let first = parts.next().unwrap_or(file);
        let rest = parts.next();
        let (theme, name) = if let Some(rest) = rest {
            if self.theme_dir(first).is_dir() || first == "common" || first.starts_with("cc_") {
                (first, rest)
            } else {
                (current_theme, file)
            }
        } else {
            (current_theme, file)
        };
        if let Some(p) = asset_in_root(&self.root, current_theme, theme, kind_dir, name, file) {
            return Some(p);
        }
        for extra in &self.extra_roots {
            // Bundled files use `theme.kind.name` flat names. Prefer a theme
            // folder that actually exists in the bundle.
            let mut cand_theme = current_theme;
            let mut cand_name = file;
            if let Some((head, tail)) = file.split_once('.') {
                if extra.join(head).is_dir() {
                    cand_theme = head;
                    cand_name = tail;
                }
            }
            if let Some(p) =
                asset_in_root(extra, current_theme, cand_theme, kind_dir, cand_name, file)
            {
                return Some(p);
            }
            if let Some(p) = asset_in_root(extra, current_theme, theme, kind_dir, name, file) {
                return Some(p);
            }
            // Last resort: the raw flat filename.
            let flat = extra.join(file);
            if flat.is_file() {
                return Some(flat);
            }
        }
        None
    }

    /// Resolve a cc_store component file.
    pub fn resolve_cc_component(
        &self,
        cc_theme: &str,
        category: &str,
        component_id: &str,
        state_file: &str,
        nested: bool,
    ) -> PathBuf {
        let base = self.cc_dir(cc_theme).join(category);
        if nested {
            base.join(component_id).join(state_file)
        } else {
            base.join(state_file)
        }
    }

    pub fn background_preview(&self, theme: &str, bg_id: &str) -> Option<PathBuf> {
        let stem = bg_id
            .trim_end_matches(".swf")
            .trim_end_matches(".SWF");
        for root in std::iter::once(&self.root).chain(self.extra_roots.iter()) {
            let (bg_theme, bg_name) = match bg_id.split_once('.') {
                Some((head, tail)) if root.join(head).is_dir() || head == "common" => {
                    (head, tail)
                }
                _ => (theme, bg_id),
            };
            let bg_stem = bg_name
                .trim_end_matches(".swf")
                .trim_end_matches(".SWF");
            for t in [bg_theme, theme, "common"] {
                for ext in ["jpg", "jpeg", "png", "JPG", "PNG"] {
                    let p = root.join(t).join("bg").join(format!("{bg_stem}.{ext}"));
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
            for ext in ["jpg", "jpeg", "png"] {
                let p = root.join(format!("{stem}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }

    pub fn prebuilt_char_action(
        &self,
        theme: &str,
        char_id: &str,
        action_file: &str,
    ) -> PathBuf {
        self.root
            .join(theme)
            .join("char")
            .join(char_id)
            .join(action_file)
    }

    pub fn sound_source(&self, theme: &str, sound_id: &str) -> Option<(PathBuf, bool)> {
        let stem = sound_id.trim_end_matches(".swf").trim_end_matches(".SWF");
        // Prefer a real MP3 sitting next to the SWF wrapper.
        for root in std::iter::once(&self.root).chain(self.extra_roots.iter()) {
            let (sound_theme, sound_name) = match sound_id.split_once('.') {
                Some((head, tail)) if root.join(head).is_dir() || head == "common" => {
                    (head, tail)
                }
                _ => (theme, sound_id),
            };
            let sound_stem = sound_name
                .trim_end_matches(".swf")
                .trim_end_matches(".SWF");
            for t in [sound_theme, theme, "common"] {
                for ext in ["mp3", "MP3", "wav", "WAV", "ogg", "OGG"] {
                    let p = root
                        .join(t)
                        .join("sound")
                        .join(format!("{sound_stem}.{ext}"));
                    if p.is_file() {
                        return Some((p, true));
                    }
                }
                let p = root.join(t).join("sound").join(sound_name);
                if p.is_file() {
                    return Some((p, false));
                }
            }
            let p = root.join("sound").join(format!("{stem}.mp3"));
            if p.is_file() {
                return Some((p, true));
            }
        }
        None
    }

    pub fn list_theme_dirs(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.root) {
            for entry in rd.flatten() {
                if entry.path().is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if self.theme_xml(&name).is_file() {
                        out.push(name);
                    }
                }
            }
        }
        out.sort();
        out
    }
}
