//! Fonts for bubbles: the classic ones, which are SWF files next to the asset
//! store, the ones installed on this computer, and files the user added.
//!
//! Everything else in Zapper sees ordinary TrueType or OpenType data. A classic
//! font is rebuilt as one when it is needed.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{bail, ensure, Context, Result};
use swf::{ShapeRecord, Tag};

use crate::decrypt::decrypt_asset_owned;
use crate::store::AssetStore;

/// Where a font comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Home {
    Classic,
    /// Files the user added.
    Own,
    Installed,
}

impl Home {
    const ALL: [Self; 3] = [Self::Classic, Self::Own, Self::Installed];

    fn prefix(self) -> &'static str {
        match self {
            Self::Classic => "classic:",
            Self::Own => "own:",
            Self::Installed => "installed:",
        }
    }

    /// What a project calls a font from here.
    pub fn id(self, family: &str) -> String {
        format!("{}{family}", self.prefix())
    }
}

/// Where a font comes from, and its name. `None` for the built-in one.
pub fn split_id(id: &str) -> Option<(Home, &str)> {
    Home::ALL.into_iter().find_map(|home| Some((home, id.strip_prefix(home.prefix())?)))
}

/// One style of a font, in a file that can hold several.
#[derive(Clone, Debug, PartialEq)]
struct Face {
    file: PathBuf,
    index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub name: String,
    regular: Option<Face>,
    bold: Option<Face>,
}

impl Family {
    /// Whether there is a choice between regular and bold.
    pub fn has_bold(&self) -> bool {
        self.regular.is_some() && self.bold.is_some()
    }

    /// TrueType or OpenType data of a style, or of the only one there is.
    pub fn load(&self, bold: bool) -> Result<Vec<u8>> {
        let (first, second) = if bold { (&self.bold, &self.regular) } else { (&self.regular, &self.bold) };
        let face = first.as_ref().or(second.as_ref()).context("a font without styles")?;
        let data = std::fs::read(&face.file).with_context(|| format!("reading {}", face.file.display()))?;
        if is_type(&face.file, "swf") {
            classic_faces(&data)?.into_iter().nth(face.index).context("the font is gone")?.build()
        } else {
            one_of(data, face.index)
        }
    }
}

// -- Looking for fonts ----------------------------------------------------

type Scan = Arc<OnceLock<Arc<Vec<Family>>>>;
static SCANS: Mutex<Option<HashMap<(Home, Vec<PathBuf>), Scan>>> = Mutex::new(None);

fn scan_of(store: &AssetStore, home: Home) -> (Vec<PathBuf>, Scan) {
    let dirs = match home {
        Home::Classic => classic_dirs(store),
        Home::Own => vec![own_dir()],
        Home::Installed => installed_dirs(),
    };
    let mut scans = SCANS.lock().unwrap_or_else(|e| e.into_inner());
    let scan = scans.get_or_insert_with(HashMap::new).entry((home, dirs.clone())).or_default().clone();
    (dirs, scan)
}

/// All fonts from one place, by name. The first time this looks through the
/// files, which can take a moment for the installed ones.
pub fn families(store: &AssetStore, home: Home) -> Arc<Vec<Family>> {
    let (dirs, scan) = scan_of(store, home);
    scan.get_or_init(|| Arc::new(look_through(&dirs, home))).clone()
}

/// Like [`families`], but `None` instead of waiting.
pub fn families_if_known(store: &AssetStore, home: Home) -> Option<Arc<Vec<Family>>> {
    scan_of(store, home).1.get().cloned()
}

/// The font a project means, if it is on this computer.
pub fn find(store: &AssetStore, id: &str) -> Option<Family> {
    let (home, name) = split_id(id)?;
    // Old movies are not strict about spaces.
    let plain = |s: &str| s.replace(' ', "").to_lowercase();
    let wanted = plain(name);
    families(store, home).iter().find(|f| plain(&f.name) == wanted).cloned()
}

/// `go/font` in Wrapper: Offline's `resources/static/static/<id>`, which is
/// near its store. `ZAPPER_FONTS` can name another folder.
fn classic_dirs(store: &AssetStore) -> Vec<PathBuf> {
    if let Some(dir) = std::env::var_os("ZAPPER_FONTS") {
        return vec![dir.into()];
    }
    let clients = store.root().ancestors().take(3).filter_map(|dir| std::fs::read_dir(dir.join("static")).ok());
    let mut found: Vec<PathBuf> =
        clients.flatten().flatten().map(|e| e.path().join("go").join("font")).filter(|p| p.is_dir()).collect();
    found.sort();
    found
}

fn own_dir() -> PathBuf {
    AssetStore::app_data_dir().join("fonts")
}

fn installed_dirs() -> Vec<PathBuf> {
    let under = |name: &str, rest: &str| std::env::var_os(name).map(|dir| PathBuf::from(dir).join(rest));
    if cfg!(windows) {
        let all = [under("WINDIR", "Fonts"), under("LOCALAPPDATA", r"Microsoft\Windows\Fonts")];
        return all.into_iter().flatten().collect();
    }
    if cfg!(target_os = "macos") {
        let all = [Some("/System/Library/Fonts".into()), Some("/Library/Fonts".into()), under("HOME", "Library/Fonts")];
        return all.into_iter().flatten().collect();
    }
    let all = [
        Some("/usr/share/fonts".into()),
        Some("/usr/local/share/fonts".into()),
        under("HOME", ".local/share/fonts"),
        under("HOME", ".fonts"),
    ];
    all.into_iter().flatten().collect()
}

fn is_type(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext))
}

fn collect_files(dir: &Path, types: &[&str], depth: usize, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect_files(&path, types, depth - 1, out);
            }
        } else if types.iter().any(|t| is_type(&path, t)) {
            out.push(path);
        }
    }
}

/// What a font says about itself.
#[derive(Clone, Debug, PartialEq)]
struct Title {
    family: String,
    bold: bool,
    index: usize,
}

fn look_through(dirs: &[PathBuf], home: Home) -> Vec<Family> {
    let types: &[&str] = if home == Home::Classic { &["swf"] } else { &["ttf", "otf", "ttc", "otc"] };
    let mut files = Vec::new();
    for dir in dirs {
        collect_files(dir, types, 5, &mut files);
    }
    files.sort();
    let read = |file: &PathBuf| match home {
        Home::Classic => classic_titles(file).unwrap_or_default(),
        _ => titles(file).unwrap_or_default(),
    };
    // Plain threads: this can be asked for from inside one of rayon's.
    let part = files.len().div_ceil(4).max(1);
    let found: Vec<(PathBuf, Vec<Title>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = files
            .chunks(part)
            .map(|some| scope.spawn(move || some.iter().map(|f| (f.clone(), read(f))).collect::<Vec<_>>()))
            .collect();
        workers.into_iter().filter_map(|w| w.join().ok()).flatten().collect()
    });
    let mut families = BTreeMap::new();
    for (file, titles) in found {
        for t in titles {
            let family = families.entry(t.family.to_lowercase()).or_insert_with(|| Family {
                name: t.family.clone(),
                regular: None,
                bold: None,
            });
            let slot = if t.bold { &mut family.bold } else { &mut family.regular };
            slot.get_or_insert(Face { file: file.clone(), index: t.index });
        }
    }
    families.into_values().collect()
}

// -- TrueType and OpenType files ------------------------------------------

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// The names and styles in a font file, without reading all of it.
fn titles(path: &Path) -> Option<Vec<Title>> {
    let mut file = File::open(path).ok()?;
    let mut read = |at: usize, len: usize| {
        let mut data = Vec::new();
        file.seek(SeekFrom::Start(at as u64)).ok()?;
        file.by_ref().take(len as u64).read_to_end(&mut data).ok()?;
        Some(data)
    };
    let start = read(0, 12)?;
    let faces = if start.starts_with(b"ttcf") {
        let count = u32_at(&start, 8)?.min(64);
        let list = read(12, count * 4)?;
        (0..count).filter_map(|i| u32_at(&list, i * 4)).collect()
    } else {
        vec![0]
    };
    let mut out = Vec::new();
    for (index, at) in faces.into_iter().enumerate() {
        let count = u16_at(&read(at, 12)?, 4)? as usize;
        let list = read(at + 12, count * 16)?;
        let mut table = |tag: &[u8; 4], most: usize| {
            let entry = list.chunks_exact(16).find(|e| e.starts_with(tag))?;
            read(u32_at(entry, 8)?, u32_at(entry, 12)?.min(most))
        };
        let Some(head) = table(b"head", 54) else { continue };
        let style = table(b"OS/2", 78).and_then(|t| u16_at(&t, 62));
        let mac = u16_at(&head, 44).unwrap_or(0);
        let (bold, italic) = style.map_or((mac & 1 > 0, mac & 2 > 0), |s| (s & 0x20 > 0, s & 1 > 0));
        let name = table(b"name", 1 << 20).and_then(|t| family_name(&t));
        let mut family = name.unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into());
        if italic && !family.to_lowercase().contains("italic") {
            family.push_str(" Italic");
        }
        out.push(Title { family, bold, index });
    }
    Some(out)
}

/// The family in a `name` table, in English if it can be had.
fn family_name(table: &[u8]) -> Option<String> {
    let count = u16_at(table, 2)? as usize;
    let texts = u16_at(table, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let field = |n: usize| u16_at(table, 6 + i * 12 + n * 2);
        let (platform, language) = (field(0)?, field(2)?);
        if field(3)? != 1 {
            continue;
        }
        let from = texts + field(5)? as usize;
        let Some(raw) = table.get(from..from + field(4)? as usize) else { continue };
        let (rank, text) = match (platform, language) {
            (1, _) => (1, raw.iter().map(|&b| if b.is_ascii() { b as char } else { '?' }).collect()),
            (_, language) => {
                let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                (if language == 0x409 { 3 } else { 2 }, String::from_utf16_lossy(&units))
            }
        };
        let text = text.trim_matches(|c: char| c.is_whitespace() || c.is_control()).to_string();
        if !text.is_empty() && best.as_ref().is_none_or(|b| rank > b.0) {
            best = Some((rank, text));
        }
    }
    best.map(|b| b.1)
}

/// Put tables together to a font file.
fn font_file(kind: [u8; 4], mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort();
    let count = tables.len() as u16;
    let steps = count.max(1).ilog2() as u16;
    let range = 16u16 << steps;
    let mut out = kind.to_vec();
    for n in [count, range, steps, (count * 16).wrapping_sub(range)] {
        out.extend(n.to_be_bytes());
    }
    let mut at = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, mut data) in tables {
        let len = data.len();
        data.resize(len.next_multiple_of(4), 0);
        let sum = data.chunks_exact(4).fold(0u32, |s, c| s.wrapping_add(u32::from_be_bytes([c[0], c[1], c[2], c[3]])));
        out.extend(tag);
        for n in [sum, at as u32, len as u32] {
            out.extend(n.to_be_bytes());
        }
        at += data.len();
        body.extend(data);
    }
    out.extend(body);
    out
}

/// One font out of a collection. A file with a single font stays as it is.
fn one_of(data: Vec<u8>, index: usize) -> Result<Vec<u8>> {
    if !data.starts_with(b"ttcf") {
        return Ok(data);
    }
    let read = || {
        let at = u32_at(&data, 12 + index * 4)?;
        let kind = data.get(at..at + 4)?.try_into().ok()?;
        let tables = (0..u16_at(&data, at + 4)? as usize).map(|i| {
            let entry = data.get(at + 12 + i * 16..at + 28 + i * 16)?;
            let from = u32_at(entry, 8)?;
            Some((entry[..4].try_into().ok()?, data.get(from..from.checked_add(u32_at(entry, 12)?)?)?.to_vec()))
        });
        Some(font_file(kind, tables.collect::<Option<_>>()?))
    };
    read().context("the font collection is damaged")
}

/// Unpack a WOFF file (<https://www.w3.org/TR/WOFF/>).
fn unpack_woff(data: &[u8]) -> Result<Vec<u8>> {
    const DAMAGED: &str = "the WOFF file is damaged";
    let kind = data.get(4..8).context(DAMAGED)?.try_into()?;
    let mut tables = Vec::new();
    for i in 0..u16_at(data, 12).context(DAMAGED)? as usize {
        let entry = data.get(44 + i * 20..64 + i * 20).context(DAMAGED)?;
        let number = |n: usize| u32_at(entry, n * 4).context(DAMAGED);
        let (from, packed, len) = (number(1)?, number(2)?, number(3)?);
        ensure!(len < 64 << 20, DAMAGED);
        let raw = data.get(from..from.checked_add(packed).context(DAMAGED)?).context(DAMAGED)?;
        let table = if packed < len {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(raw).take(len as u64).read_to_end(&mut out).context(DAMAGED)?;
            out
        } else {
            raw.to_vec()
        };
        ensure!(table.len() == len, DAMAGED);
        tables.push((entry[..4].try_into()?, table));
    }
    Ok(font_file(kind, tables))
}

/// Read a font file the user chose, as TrueType or OpenType data.
pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    let data = std::fs::read(path)?;
    match data.get(..4) {
        Some(b"wOFF") => unpack_woff(&data),
        Some(b"wOF2") => bail!("WOFF2 is not supported. Use the TTF or WOFF version"),
        Some([0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf") => Ok(data),
        _ => bail!("it is not a TTF, OTF or WOFF font"),
    }
}

/// Keep data from [`read_file`] with the user's own fonts, so projects still
/// have it when the original file is gone. Returns what projects call it.
pub fn keep(path: &Path, data: &[u8]) -> Result<String> {
    let dir = own_dir();
    std::fs::create_dir_all(&dir)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = match data.get(..4) {
        Some(b"OTTO") => "otf",
        Some(b"ttcf") => "ttc",
        _ => "ttf",
    };
    let same = |p: &PathBuf| std::fs::read(p).is_ok_and(|d| d == data);
    let to = (1..)
        .map(|n| dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} {n}.{ext}") }))
        .find(|p| !p.exists() || same(p))
        .expect("an unused file name exists");
    if !to.exists() {
        std::fs::write(&to, data)?;
    }
    if let Some(scans) = SCANS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        scans.retain(|(home, _), _| *home != Home::Own);
    }
    let title = titles(&to).and_then(|t| t.into_iter().next()).context("the font has no letters")?;
    Ok(Home::Own.id(&title.family))
}

// -- Classic fonts --------------------------------------------------------

/// Letters are drawn on a square this large. The classic ones have 20480 steps,
/// more than a TrueType font can.
const EM: u16 = 5120;

/// A point, and whether the line goes through it rather than bending towards it.
type Point = (i16, i16, bool);

struct Letter {
    code: u16,
    advance: u16,
    lines: Vec<Vec<Point>>,
}

struct ClassicFace {
    title: Title,
    ascent: i16,
    descent: i16,
    letters: Vec<Letter>,
}

fn classic_titles(path: &Path) -> Result<Vec<Title>> {
    Ok(classic_faces(&std::fs::read(path)?)?.into_iter().map(|f| f.title).collect())
}

fn classic_faces(data: &[u8]) -> Result<Vec<ClassicFace>> {
    let bytes = decrypt_asset_owned(data)?;
    let buf = swf::decompress_swf(&bytes[..])?;
    let parsed = swf::parse_swf(&buf)?;
    let encoding = swf::SwfStr::encoding_for_version(parsed.header.version());
    let mut faces = Vec::new();
    for tag in &parsed.tags {
        let Tag::DefineFont2(font) = tag else { continue };
        // Version 3 fonts are drawn twenty times finer.
        let step = if font.version >= 3 { EM as f64 / 20480.0 } else { EM as f64 / 1024.0 };
        let sized = |n: f64| (n * step).round().clamp(-32000.0, 32000.0) as i16;
        let letters = font.glyphs.iter().map(|g| {
            let lines = outline(&g.shape_records, &sized);
            let mut advance = sized(g.advance as f64).max(0) as u16;
            if font.layout.is_none() {
                // Without measurements, just a little more than the ink.
                let right = lines.iter().flatten().map(|p| p.0).max().unwrap_or(EM as i16 / 4);
                advance = right.max(0) as u16 + EM / 16;
            }
            Letter { code: g.code, advance, lines }
        });
        let letters: Vec<_> = letters.collect();
        let (ascent, descent) = match &font.layout {
            Some(l) if l.ascent > 0 => (sized(l.ascent as f64), sized(l.descent as f64)),
            _ => ((EM / 10 * 9) as i16, (EM / 4) as i16),
        };
        let name = font.name.to_string_lossy(encoding);
        let title = Title {
            family: name.trim_matches(|c: char| c.is_whitespace() || c.is_control()).to_string(),
            bold: font.flags.contains(swf::FontFlag::IS_BOLD),
            index: faces.len(),
        };
        faces.push(ClassicFace { title, ascent, descent, letters });
    }
    Ok(faces)
}

/// The closed lines around a letter. Up is positive, unlike in SWF files.
fn outline(records: &[ShapeRecord], sized: &impl Fn(f64) -> i16) -> Vec<Vec<Point>> {
    const TWIPS: f64 = 20.0;
    let (mut x, mut y) = (0.0, 0.0);
    let mut lines: Vec<Vec<Point>> = Vec::new();
    for record in records {
        let mut go = |dx: f64, dy: f64, on: bool, lines: &mut Vec<Vec<Point>>| {
            let from = (sized(x), sized(-y), true);
            (x, y) = (x + dx * TWIPS, y + dy * TWIPS);
            if lines.is_empty() {
                lines.push(Vec::new());
            }
            let line = lines.last_mut().expect("just added");
            if line.is_empty() {
                line.push(from);
            }
            line.push((sized(x), sized(-y), on));
        };
        match record {
            ShapeRecord::StyleChange(d) => {
                if let Some(to) = &d.move_to {
                    (x, y) = (to.x.to_pixels() * TWIPS, to.y.to_pixels() * TWIPS);
                    lines.push(Vec::new());
                }
            }
            ShapeRecord::StraightEdge { delta } => {
                go(delta.dx.to_pixels(), delta.dy.to_pixels(), true, &mut lines);
            }
            ShapeRecord::CurvedEdge { control_delta: c, anchor_delta: a } => {
                go(c.dx.to_pixels(), c.dy.to_pixels(), false, &mut lines);
                go(a.dx.to_pixels(), a.dy.to_pixels(), true, &mut lines);
            }
        }
    }
    for line in &mut lines {
        // TrueType lines close by themselves.
        while line.len() > 1 && line.first() == line.last() {
            line.pop();
        }
    }
    lines.retain(|l| l.len() > 2);
    lines
}

impl ClassicFace {
    /// The font as a TrueType file with what is needed to draw text.
    fn build(mut self) -> Result<Vec<u8>> {
        self.letters.sort_by_key(|l| l.code);
        self.letters.dedup_by_key(|l| l.code);
        self.letters.retain(|l| l.code != 0xFFFF);
        ensure!(!self.letters.is_empty(), "the font has no letters");
        // The first letter stands for all that are missing: an empty box.
        let (l, r, top) = (EM as i16 / 16, EM as i16 / 2, EM as i16 / 10 * 7);
        let edge = EM as i16 / 24;
        let missing = Letter {
            code: 0,
            advance: EM / 16 * 9,
            lines: vec![
                vec![(l, 0, true), (l, top, true), (r, top, true), (r, 0, true)],
                vec![
                    (l + edge, edge, true),
                    (r - edge, edge, true),
                    (r - edge, top - edge, true),
                    (l + edge, top - edge, true),
                ],
            ],
        };
        let codes: Vec<u16> = self.letters.iter().map(|l| l.code).collect();
        let letters: Vec<&Letter> = std::iter::once(&missing).chain(&self.letters).collect();

        let (mut glyf, mut loca, mut hmtx) = (Vec::new(), Vec::new(), Vec::new());
        let (mut most_points, mut most_lines) = (0, 0);
        for letter in &letters {
            loca.extend((glyf.len() as u32).to_be_bytes());
            let points = || letter.lines.iter().flatten();
            let left = points().map(|p| p.0).min().unwrap_or(0);
            put(&mut hmtx, &[letter.advance as i16, left]);
            let count = points().count();
            if count == 0 {
                continue;
            }
            ensure!(count < 0xFFFF, "a letter has too many points");
            most_points = most_points.max(count);
            most_lines = most_lines.max(letter.lines.len());
            let right = points().map(|p| p.0).max().unwrap_or(0);
            let (low, high) = points().fold((i16::MAX, i16::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
            put(&mut glyf, &[letter.lines.len() as i16, left, low, right, high]);
            let mut end = 0;
            for line in &letter.lines {
                end += line.len();
                glyf.extend((end as u16 - 1).to_be_bytes());
            }
            put(&mut glyf, &[0]);
            glyf.extend(points().map(|p| p.2 as u8));
            for axis in [|p: &Point| p.0, |p: &Point| p.1] {
                let mut before = 0;
                for p in points() {
                    put(&mut glyf, &[axis(p).wrapping_sub(before)]);
                    before = axis(p);
                }
            }
            glyf.resize(glyf.len().next_multiple_of(4), 0);
        }
        loca.extend((glyf.len() as u32).to_be_bytes());

        let mut head = Vec::new();
        put(&mut head, &[1, 0, 1, 0, 0, 0]);
        head.extend(0x5F0F_3CF5u32.to_be_bytes());
        put(&mut head, &[0, EM as i16]);
        head.extend([0; 16]);
        put(&mut head, &[0, -(self.descent), EM as i16, self.ascent]);
        put(&mut head, &[self.title.bold as i16, 8, 2, 1, 0]);

        let count = letters.len() as i16;
        let widest = letters.iter().map(|l| l.advance).max().unwrap_or(0) as i16;
        let mut hhea = Vec::new();
        put(&mut hhea, &[1, 0, self.ascent, -self.descent, 0, widest, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, count]);
        let mut maxp = Vec::new();
        put(&mut maxp, &[1, 0, count, most_points as i16, most_lines as i16, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);

        let tables = [
            (*b"cmap", letter_map(&codes)),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
        ];
        Ok(font_file([0, 1, 0, 0], tables.into()))
    }
}

fn put(out: &mut Vec<u8>, numbers: &[i16]) {
    out.extend(numbers.iter().flat_map(|n| n.to_be_bytes()));
}

/// A `cmap` table for sorted characters whose letters come in the same order,
/// starting at 1.
fn letter_map(codes: &[u16]) -> Vec<u8> {
    // Characters in a row share an entry: first, last and what to add.
    let mut rows: Vec<(u16, u16, u16)> = Vec::new();
    for (i, &code) in codes.iter().enumerate() {
        match rows.last_mut() {
            Some(row) if row.1.checked_add(1) == Some(code) => row.1 = code,
            _ => rows.push((code, code, (i as u16 + 1).wrapping_sub(code))),
        }
    }
    rows.push((0xFFFF, 0xFFFF, 1));
    let count = rows.len() as u16;
    let steps = count.ilog2() as u16;
    let range = 2u16 << steps;
    let mut words = vec![0, 1, 3, 1, 0, 12];
    words.extend([4, 16 + count * 8, 0, count * 2, range, steps, count * 2 - range]);
    words.extend(rows.iter().map(|r| r.1));
    words.push(0);
    words.extend(rows.iter().map(|r| r.0));
    words.extend(rows.iter().map(|r| r.2));
    words.extend(rows.iter().map(|_| 0));
    words.into_iter().flat_map(u16::to_be_bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_name_fonts_by_where_they_are_from() {
        assert_eq!(split_id(&Home::Own.id("My: Font")), Some((Home::Own, "My: Font")));
        assert_eq!(split_id(""), None);
        assert_eq!(split_id("Arial"), None);
    }

    #[test]
    fn classic_fonts_become_font_files() {
        let square = |size: i16| vec![vec![(0, 0, true), (0, size, true), (size, size, true), (size, 0, true)]];
        let letter = |code: u16, size: i16| Letter { code, advance: 600, lines: square(size) };
        let title = Title { family: "Test".into(), bold: true, index: 0 };
        // Out of order, and one of them twice.
        let letters = vec![letter(66, 200), letter(65, 100), letter(66, 300), letter(0xE9, 400)];
        let data = ClassicFace { title, ascent: 900, descent: 200, letters }.build().unwrap();
        let table = |tag: &[u8]| {
            let entry = data[12..].chunks_exact(16).find(|e| e.starts_with(tag)).unwrap();
            let from = u32_at(entry, 8).unwrap();
            data[from..from + u32_at(entry, 12).unwrap()].to_vec()
        };
        assert_eq!(table(b"head").len(), 54);
        assert_eq!(table(b"hhea").len(), 36);
        assert_eq!(table(b"maxp").len(), 32);
        assert_eq!(table(b"hmtx").len(), 4 * 4);
        assert_eq!(table(b"loca").len(), 5 * 4);
        let map = table(b"cmap");
        // A and B share an entry, é has its own, and the last one ends the list.
        assert_eq!(u16_at(&map, 18), Some(6));
        assert_eq!(map.len(), 12 + u16_at(&map, 14).unwrap() as usize);
    }

    #[test]
    fn broken_files_are_refused() {
        let path = std::env::temp_dir().join(format!("zapper-font-{}.woff", std::process::id()));
        for bad in [&b"wOFF"[..], b"wOFFOTTO\0\0\0\0\0\x05", b"wOF2", b"GIF8", b""] {
            std::fs::write(&path, bad).unwrap();
            assert!(read_file(&path).is_err(), "{bad:?}");
            assert!(titles(&path).unwrap_or_default().is_empty(), "{bad:?}");
        }
        assert!(one_of(b"ttcf\0\0\0\0\0\0\0\x01\0\0\xFF\xFF".to_vec(), 0).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
