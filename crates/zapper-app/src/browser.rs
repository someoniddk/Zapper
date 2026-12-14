//! A small file picker. It opens instantly and follows the dark theme, which
//! the desktop's own picker might not.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, ScrollArea};

use crate::theme::{self, DANGER, MUTED};

struct Entry {
    path: PathBuf,
    name: String,
    folder: bool,
    size: u64,
}

pub struct FileBrowser {
    dir: PathBuf,
    path_text: String,
    /// File types to offer, without the dot.
    types: &'static [&'static str],
    /// Contents of `dir`, or why it could not be read.
    listing: Option<Result<Vec<Entry>, String>>,
    error: Option<String>,
}

impl FileBrowser {
    pub fn new(types: &'static [&'static str]) -> Self {
        Self {
            dir: PathBuf::new(),
            path_text: String::new(),
            types,
            listing: None,
            error: None,
        }
    }

    /// Look at the folder again, starting in `start` the first time.
    pub fn open(&mut self, start: Option<&Path>) {
        self.error = None;
        self.listing = None;
        if !self.dir.is_dir() {
            let home = home_dir();
            self.dir = start
                .map(Path::to_path_buf)
                .into_iter()
                .chain([home.join("Downloads"), home])
                .find(|p| p.is_dir())
                .unwrap_or_else(|| PathBuf::from("/"));
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Draw the picker. Returns a file the user chose.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<PathBuf> {
        let mut chosen = None;
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(DANGER));
        }
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.path_text)
                    .hint_text("Paste a file or folder path")
                    .desired_width(ui.available_width() - 60.0),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Go").clicked() || enter {
                let path = clean_path(&self.path_text);
                if path.is_dir() {
                    self.dir = path;
                    self.listing = None;
                    self.error = None;
                } else if path.is_file() {
                    chosen = Some(path);
                } else {
                    self.error = Some(format!("Nothing found at {}", path.display()));
                }
            }
        });
        let mut go_to = None;
        ui.horizontal(|ui| {
            if ui.button("Up").clicked() {
                go_to = self.dir.parent().map(Path::to_path_buf);
            }
            for name in ["", "Downloads", "Desktop", "Documents", "Music", "Videos"] {
                let path = home_dir().join(name);
                let label = if name.is_empty() { "Home" } else { name };
                if path.is_dir() && ui.button(label).clicked() {
                    go_to = Some(path);
                }
            }
            if ui.button("Refresh").clicked() {
                self.listing = None;
            }
        });
        ui.label(RichText::new(self.dir.display().to_string()).color(MUTED).size(12.0));
        ui.separator();
        let (dir, types) = (&self.dir, self.types);
        match self.listing.get_or_insert_with(|| list(dir, types)) {
            Err(e) => {
                ui.label(RichText::new(&*e).color(DANGER));
            }
            Ok(entries) if entries.is_empty() => {
                theme::muted(ui, format!("No folders or {} files here.", types.join(", ")));
            }
            Ok(entries) => {
                let height = ui.spacing().interact_size.y;
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .min_scrolled_height(260.0)
                    .show_rows(ui, height, entries.len(), |ui, rows| {
                        for e in &entries[rows] {
                            let label = if e.folder {
                                format!("{}/", e.name)
                            } else {
                                format!("{}   ({})", e.name, size_text(e.size))
                            };
                            let text = RichText::new(label)
                                .color(if e.folder { MUTED } else { theme::TEXT });
                            if ui.selectable_label(false, text).clicked() {
                                if e.folder {
                                    go_to = Some(e.path.clone());
                                } else {
                                    chosen = Some(e.path.clone());
                                }
                            }
                        }
                    });
            }
        }
        if let Some(dir) = go_to {
            self.dir = dir;
            self.listing = None;
            self.error = None;
        }
        chosen
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Accept paths the way file managers copy them.
fn clean_path(text: &str) -> PathBuf {
    let text = text.trim().trim_matches(['"', '\'']);
    let text = text.strip_prefix("file://").unwrap_or(text);
    match text.strip_prefix("~/") {
        Some(rest) => home_dir().join(rest),
        None => PathBuf::from(text),
    }
}

fn list(dir: &Path, types: &[&str]) -> Result<Vec<Entry>, String> {
    let read = std::fs::read_dir(dir).map_err(|e| format!("Can't open this folder: {e}"))?;
    let mut out: Vec<Entry> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            let meta = std::fs::metadata(&path).ok()?;
            let wanted = path
                .extension()
                .is_some_and(|x| types.iter().any(|t| x.eq_ignore_ascii_case(t)));
            (!name.starts_with('.') && (meta.is_dir() || wanted)).then_some(Entry {
                folder: meta.is_dir(),
                size: meta.len(),
                path,
                name,
            })
        })
        .collect();
    // Files first: they are what this window is for.
    out.sort_by_key(|e| (e.folder, e.name.to_lowercase()));
    Ok(out)
}

fn size_text(bytes: u64) -> String {
    match bytes {
        0..=1_048_575 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}
