//! Inspect legacy data without executing it: cargo run -p zapper-assets --example inspect -- FILE
use anyhow::Result;
use swf::Tag;

fn tags(items: &[Tag<'_>], indent: usize) {
    let pad = " ".repeat(indent);
    for tag in items {
        match tag {
            Tag::DefineSprite(s) => {
                println!("{pad}Sprite {} frames={}", s.id, s.num_frames);
                tags(&s.tags, indent + 2);
            }
            Tag::DefineShape(s) => println!("{pad}Shape {} styles={:?} records={}", s.id, s.styles, s.shape.len()),
            Tag::DefineMorphShape(s) => println!("{pad}Morph {} start_styles={:?} start={:?} end={:?}", s.id, s.start.fill_styles, s.start.shape.first(), s.end.shape.first()),
            Tag::PlaceObject(p) => println!("{pad}Place depth={} {:?} name={:?} clip_depth={:?} matrix={:?} ratio={:?}", p.depth, p.action, p.name, p.clip_depth, p.matrix, p.ratio),
            Tag::ShowFrame => println!("{pad}ShowFrame"),
            Tag::RemoveObject(r) => println!("{pad}Remove {}", r.depth),
            Tag::ExportAssets(e) => println!("{pad}Exports {e:?}"),
            Tag::SymbolClass(e) => println!("{pad}Classes {e:?}"),
            Tag::FrameLabel(l) => println!("{pad}Label {:?}", l.label),
            Tag::ImportAssets { url, imports } => {
                println!("{pad}ImportAssets url={url:?} imports={imports:?}")
            }
            Tag::DoAbc2(abc) => {
                println!("{pad}DoAbc2 name={:?} len={}", abc.name, abc.data.len());
                let strings = abc_strings(abc.data);
                println!("{pad}  strings({}): {:?}", strings.len(), strings);
            }
            other => {
                let dbg = format!("{other:?}");
                let short: String = dbg.chars().take(160).collect();
                println!("{pad}Other {short}");
            }
        }
    }
}

/// Pull printable strings from an ABC constant pool (rough heuristic).
fn abc_strings(data: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for &b in data {
        if b.is_ascii_graphic() || b == b' ' || b == b'.' {
            cur.push(b as char);
        } else {
            if cur.len() >= 3 {
                out.push(cur.clone());
            }
            cur.clear();
        }
    }
    if cur.len() >= 3 {
        out.push(cur);
    }
    out.dedup();
    out.into_iter().take(200).collect()
}

fn main() -> Result<()> {
    let path = std::env::args().nth(1).expect("SWF path");
    let bytes = zapper_assets::decrypt::decrypt_asset_owned(&std::fs::read(path)?)?;
    let buf = swf::decompress_swf(&bytes[..])?;
    let swf = swf::parse_swf(&buf)?;
    println!("{:?}", swf.header);
    tags(&swf.tags, 0);
    Ok(())
}
