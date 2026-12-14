//! Importing classic movies (the ZIP files Wrapper: Offline and GoAnimate
//! archives use).
//!
//! The work happens on its own thread. Whatever is wrong with a file, the
//! editor stays usable and the user gets either the movie or a reason.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, RichText};
use zapper_assets::store::AssetStore;
use zapper_core::Project;

use crate::browser::FileBrowser;
use crate::theme::{self, DANGER};

pub struct Imported {
    pub project: Project,
    pub warnings: Vec<String>,
}

struct Job {
    name: String,
    started: Instant,
    rx: mpsc::Receiver<Result<Imported, String>>,
}

pub struct ImportUi {
    pub open: bool,
    pub error: Option<String>,
    browser: FileBrowser,
    job: Option<Job>,
}

impl Default for ImportUi {
    fn default() -> Self {
        Self {
            open: false,
            error: None,
            browser: FileBrowser::new(&["zip"]),
            job: None,
        }
    }
}

impl ImportUi {
    pub fn show(&mut self, start_dir: Option<&Path>) {
        self.open = true;
        self.error = None;
        self.browser.open(start_dir);
    }

    pub fn dir(&self) -> &Path {
        self.browser.dir()
    }

    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }

    pub fn start(&mut self, path: PathBuf, ctx: &egui::Context) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let (tx, rx) = mpsc::channel();
        self.job = Some(Job {
            name,
            started: Instant::now(),
            rx,
        });
        self.error = None;
        self.open = true;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| import(&path))
                .unwrap_or_else(|_| Err("This file is damaged in a way Zapper can't read.".into()));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    /// Take the finished movie, if there is one.
    pub fn poll(&mut self) -> Option<Imported> {
        let result = match self.job.as_ref()?.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("The import stopped unexpectedly.".into()),
        };
        self.job = None;
        match result {
            Ok(movie) => {
                self.open = false;
                Some(movie)
            }
            Err(e) => {
                self.error = Some(e);
                self.open = true;
                None
            }
        }
    }

    /// Draw the window. Returns a file the user chose.
    pub fn window(&mut self, ctx: &egui::Context) -> Option<PathBuf> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let mut chosen = None;
        egui::Window::new("Import a classic movie")
            .open(&mut open)
            .collapsible(false)
            .default_size([540.0, 440.0])
            .show(ctx, |ui| {
                if let Some(job) = &self.job {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!(
                            "Importing {} ({:.0}s)",
                            job.name,
                            job.started.elapsed().as_secs_f32()
                        ));
                    });
                    theme::muted(ui, "You can close this window and keep working.");
                    return;
                }
                theme::muted(
                    ui,
                    "Choose a movie ZIP below, or drop one anywhere on the Zapper window.",
                );
                if let Some(e) = &self.error {
                    ui.label(RichText::new(e).color(DANGER));
                }
                chosen = self.browser.ui(ui);
            });
        self.open = open;
        chosen
    }
}

fn import(path: &Path) -> Result<Imported, String> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    // Kept with the user's projects: a saved project needs these files later.
    let dest = AssetStore::app_data_dir()
        .join("imports")
        .join(format!("{}-{stamp}", crate::app::slug(&stem)));
    match zapper_assets::import::import_zip(path, &dest) {
        Ok(movie) => {
            let mut project = movie.project;
            project.assets_root = Some(movie.assets_dir.display().to_string());
            if project.title.trim().is_empty() || project.title == "Imported video" {
                project.title = stem;
            }
            Ok(Imported {
                project,
                warnings: movie.warnings,
            })
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dest);
            Err(format!("Couldn't import {}: {e:#}", path.display()))
        }
    }
}
