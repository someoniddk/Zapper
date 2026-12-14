//! Characters that belong to the user instead of to one video.
//!
//! Every character saved in the Character Creator is a file of its own in the
//! Zapper data folder, so it is there in every video and can be copied to
//! someone else's computer.

use std::path::{Path, PathBuf};

use zapper_assets::store::AssetStore;
use zapper_core::Character;

use crate::prefs::write_atomic;

pub struct CharacterLibrary {
    dir: PathBuf,
    /// Newest first.
    characters: Vec<Character>,
}

impl CharacterLibrary {
    pub fn load() -> Self {
        Self::at(AssetStore::app_data_dir().join("characters"))
    }

    fn at(dir: PathBuf) -> Self {
        let mut found: Vec<_> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let character = read(&e.path())?;
                let changed = e.metadata().and_then(|m| m.modified()).ok();
                Some((changed, character))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0));
        let mut library = Self {
            dir,
            characters: Vec::new(),
        };
        for (_, character) in found {
            // A file somebody copied by hand can repeat a character.
            if library.get(&character.id).is_none() {
                library.characters.push(character);
            }
        }
        library
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn len(&self) -> usize {
        self.characters.len()
    }

    pub fn get(&self, id: &str) -> Option<&Character> {
        self.characters.iter().find(|c| c.id == id)
    }

    pub fn of_theme<'a>(&'a self, theme_id: &'a str) -> impl Iterator<Item = &'a Character> {
        self.characters.iter().filter(move |c| c.theme_id == theme_id)
    }

    /// Add a character, or replace the one with the same id.
    pub fn save(&mut self, character: &Character) -> anyhow::Result<()> {
        write_atomic(&self.path(&character.id), &serde_json::to_vec_pretty(character)?)?;
        self.characters.retain(|c| c.id != character.id);
        self.characters.insert(0, character.clone());
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> anyhow::Result<()> {
        let path = self.path(id);
        if path.exists() {
            std::fs::remove_file(path)?;
        } else if let Some(path) = self.file_holding(id) {
            std::fs::remove_file(path)?;
        }
        self.characters.retain(|c| c.id != id);
        Ok(())
    }

    /// A character copied in by hand can have any file name.
    fn file_holding(&self, id: &str) -> Option<PathBuf> {
        let files = std::fs::read_dir(&self.dir).ok()?.flatten();
        files
            .map(|e| e.path())
            .find(|p| read(p).is_some_and(|c| c.id == id))
    }

    fn path(&self, id: &str) -> PathBuf {
        let safe: String = id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || "_-".contains(c) { c } else { '_' })
            .collect();
        self.dir.join(format!("{safe}.json"))
    }
}

/// Read a character file. Anything else gives `None`.
pub fn read(path: &Path) -> Option<Character> {
    if path.extension()? != "json" {
        return None;
    }
    let character: Character = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (!character.id.is_empty() && !character.theme_id.is_empty()).then_some(character)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("zapper-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut library = CharacterLibrary::at(dir.clone());
        assert_eq!(library.len(), 0);
        let mut hero = Character {
            id: "char_1".into(),
            name: "Hero".into(),
            theme_id: "custom".into(),
            ..Default::default()
        };
        library.save(&hero).unwrap();
        hero.name = "Renamed".into();
        library.save(&hero).unwrap();
        library
            .save(&Character {
                id: "char/../2".into(),
                theme_id: "anime".into(),
                ..hero.clone()
            })
            .unwrap();
        std::fs::write(dir.join("notes.json"), b"{}").unwrap();
        std::fs::write(dir.join("broken.json"), b"oops").unwrap();

        let mut library = CharacterLibrary::at(dir.clone());
        assert_eq!(library.len(), 2);
        let names: Vec<&str> = library.of_theme("custom").map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Renamed"]);

        // A copy under another name is the same character.
        std::fs::rename(dir.join("char_1.json"), dir.join("from a friend.json")).unwrap();
        library.remove("char_1").unwrap();
        assert_eq!(CharacterLibrary::at(dir.clone()).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
