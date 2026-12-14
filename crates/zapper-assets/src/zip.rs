//! Minimal ZIP reader for legacy movie archives.
//!
//! Archived GoAnimate projects are ordinary ZIP files; the only compression
//! methods the service ever produced are "stored" and "deflate". Reading the
//! central directory directly keeps the importer dependency-free beyond the
//! `flate2` crate that is already part of the asset pipeline.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use flate2::read::DeflateDecoder;

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub compressed_size: usize,
    pub uncompressed_size: usize,
    local_offset: usize,
}

pub struct ZipArchive {
    data: Vec<u8>,
    entries: Vec<ZipEntry>,
}

impl ZipArchive {
    pub fn open(path: &Path) -> Result<Self> {
        let data = std::fs::read(path)
            .with_context(|| format!("reading archive {}", path.display()))?;
        Self::from_bytes(data)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Self> {
        // End of central directory record: 22 bytes plus an optional comment.
        let search_start = data.len().saturating_sub(65_557);
        let mut eocd = None;
        for i in (search_start..data.len().saturating_sub(21)).rev() {
            if data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
                eocd = Some(i);
                break;
            }
        }
        let eocd = eocd.context("ZIP archive has no central directory")?;
        let count = u16::from_le_bytes([data[eocd + 10], data[eocd + 11]]) as usize;
        let cd_offset =
            u32::from_le_bytes(data[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        let mut pos = cd_offset;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            if pos + 46 > data.len() || data[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
                anyhow::bail!("ZIP central directory is corrupt");
            }
            let method = u16::from_le_bytes([data[pos + 10], data[pos + 11]]);
            let compressed_size =
                u32::from_le_bytes(data[pos + 20..pos + 24].try_into().unwrap()) as usize;
            let uncompressed_size =
                u32::from_le_bytes(data[pos + 24..pos + 28].try_into().unwrap()) as usize;
            let name_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
            let extra_len = u16::from_le_bytes([data[pos + 30], data[pos + 31]]) as usize;
            let comment_len = u16::from_le_bytes([data[pos + 32], data[pos + 33]]) as usize;
            let local_offset =
                u32::from_le_bytes(data[pos + 42..pos + 46].try_into().unwrap()) as usize;
            let name_start = pos + 46;
            let name_end = name_start + name_len;
            if name_end > data.len() {
                anyhow::bail!("ZIP entry name runs past the archive");
            }
            let name = String::from_utf8_lossy(&data[name_start..name_end]).replace('\\', "/");
            // Names ending in a slash are folders, not files.
            if !name.is_empty() && !name.ends_with('/') {
                entries.push(ZipEntry {
                    name,
                    method,
                    compressed_size,
                    uncompressed_size,
                    local_offset,
                });
            }
            pos = name_end + extra_len + comment_len;
        }
        // A movie that was unzipped and zipped again usually sits in a folder.
        if !entries.iter().any(|e| e.name == "movie.xml") {
            let folder = entries
                .iter()
                .filter_map(|e| e.name.strip_suffix("movie.xml"))
                .find(|p| p.ends_with('/'))
                .map(str::to_string);
            if let Some(folder) = folder {
                for e in &mut entries {
                    if let Some(rest) = e.name.strip_prefix(&folder) {
                        e.name = rest.to_string();
                    }
                }
            }
        }
        Ok(Self { data, entries })
    }

    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    pub fn find(&self, name: &str) -> Option<&ZipEntry> {
        self.entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }

    pub fn find_ending_with(&self, suffix: &str) -> Option<&ZipEntry> {
        self.entries
            .iter()
            .find(|e| e.name.to_ascii_lowercase().ends_with(&suffix.to_ascii_lowercase()))
    }

    pub fn read(&self, entry: &ZipEntry) -> Result<Vec<u8>> {
        let pos = entry.local_offset;
        if pos + 30 > self.data.len() || self.data[pos..pos + 4] != [0x50, 0x4b, 0x03, 0x04] {
            anyhow::bail!("ZIP local header is corrupt for {}", entry.name);
        }
        let name_len = u16::from_le_bytes([self.data[pos + 26], self.data[pos + 27]]) as usize;
        let extra_len = u16::from_le_bytes([self.data[pos + 28], self.data[pos + 29]]) as usize;
        let start = pos + 30 + name_len + extra_len;
        let end = start + entry.compressed_size;
        if end > self.data.len() {
            anyhow::bail!("ZIP entry payload runs past the archive: {}", entry.name);
        }
        let raw = &self.data[start..end];
        match entry.method {
            0 => Ok(raw.to_vec()),
            8 => {
                let mut out = Vec::with_capacity(entry.uncompressed_size.min(16 << 20));
                DeflateDecoder::new(raw)
                    .read_to_end(&mut out)
                    .with_context(|| format!("deflating {}", entry.name))?;
                Ok(out)
            }
            other => anyhow::bail!(
                "unsupported ZIP compression method {other} for {}",
                entry.name
            ),
        }
    }

    pub fn read_name(&self, name: &str) -> Result<Option<Vec<u8>>> {
        match self.find(name) {
            Some(entry) => Ok(Some(self.read(entry)?)),
            None => Ok(None),
        }
    }
}
