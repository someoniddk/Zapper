//! Dump printable strings from every DoAbc2 tag in a SWF.
//!
//! cargo run -p zapper-assets --example swfstrings -- FILE.swf

use anyhow::Result;
use swf::Tag;

fn main() -> Result<()> {
    let path = std::env::args().nth(1).expect("SWF path");
    let bytes = zapper_assets::decrypt::decrypt_asset_owned(&std::fs::read(path)?)?;
    let buf = swf::decompress_swf(&bytes[..])?;
    let swf = swf::parse_swf(&buf)?;
    fn walk(tags: &[Tag<'_>]) {
        for tag in tags {
            match tag {
                Tag::DefineSprite(s) => walk(&s.tags),
                Tag::DoAbc2(abc) => {
                    let data = abc.data;
                    let mut cur = String::new();
                    for &b in data {
                        if b.is_ascii_graphic() || b == b' ' || b == b'.' {
                            cur.push(b as char);
                        } else {
                            if cur.len() >= 3 {
                                println!("{cur}");
                            }
                            cur.clear();
                        }
                    }
                    if cur.len() >= 3 {
                        println!("{cur}");
                    }
                }
                _ => {}
            }
        }
    }
    walk(&swf.tags);
    Ok(())
}
