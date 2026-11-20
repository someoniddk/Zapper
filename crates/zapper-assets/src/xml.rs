//! A tiny DOM used for the legacy theme XML files.
//!
//! The original XML is inconsistent and very deeply nested. A forgiving tree
//! is easier to reason about than dozens of serde structs, and parsing a full
//! theme takes only a few milliseconds.

use std::collections::BTreeMap;

use anyhow::Result;
use quick_xml::events::Event;
use quick_xml::Reader;
use quick_xml::XmlVersion;

#[derive(Clone, Debug, Default)]
pub struct XmlNode {
    pub name: String,
    pub attrs: BTreeMap<String, String>,
    pub text: String,
    pub children: Vec<XmlNode>,
}

impl XmlNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(|s| s.as_str())
    }

    pub fn attr_bool(&self, name: &str) -> bool {
        matches!(self.attr(name), Some("Y" | "y" | "1" | "true" | "TRUE"))
    }

    pub fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn child_text(&self, name: &str) -> Option<&str> {
        self.child(name).map(|c| c.text.trim()).filter(|s| !s.is_empty())
    }

    pub fn text_trim(&self) -> &str {
        self.text.trim()
    }

    pub fn descendants<'a>(&'a self, name: &'a str, out: &mut Vec<&'a XmlNode>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.descendants(name, out);
        }
    }
}

/// Parse an XML document into a single root node.
pub fn parse_xml(src: &str) -> Result<XmlNode> {
    let mut reader = Reader::from_str(src);
    reader.config_mut().trim_text(true);
    reader.config_mut().allow_dangling_amp = true;
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root: Option<XmlNode> = None;

    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let mut node = XmlNode {
                    name: String::from_utf8_lossy(e.name().as_ref()).to_string(),
                    ..Default::default()
                };
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                    let val = attr
                        .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
                        .map(|c| c.to_string())
                        .unwrap_or_default();
                    node.attrs.insert(key, val);
                }
                stack.push(node);            }
            Event::Empty(e) => {
                let mut node = XmlNode {
                    name: String::from_utf8_lossy(e.name().as_ref()).to_string(),
                    ..Default::default()
                };
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                    let val = attr
                        .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
                        .map(|c| c.to_string())
                        .unwrap_or_default();
                    node.attrs.insert(key, val);
                }
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else if root.is_none() {
                    root = Some(node);
                }
            }
            Event::Text(e) => {
                if let Some(parent) = stack.last_mut() {
                    parent.text.push_str(&e.decode().unwrap_or_default());
                }
            }
            Event::CData(e) => {
                if let Some(parent) = stack.last_mut() {
                    parent.text.push_str(&e.decode().unwrap_or_default());
                }
            }
            Event::GeneralRef(e) => {
                if let Some(parent) = stack.last_mut() {
                    let name = e.decode().unwrap_or_default();
                    let ch = match name.as_ref() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    };
                    parent.text.push_str(ch);
                }
            }
            Event::End(_) => {
                if let Some(node) = stack.pop() {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else if root.is_none() {
                        root = Some(node);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    root.ok_or_else(|| anyhow::anyhow!("empty XML document"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_theme() {
        let doc = r#"<theme id="custom"><background id="bg.swf" name="Room &amp; Kitchen"/><prop id="P1"><file>common.a.swf</file></prop></theme>"#;
        let root = parse_xml(doc).unwrap();
        assert_eq!(root.name, "theme");
        assert_eq!(root.attr("id"), Some("custom"));
        assert_eq!(root.child("background").unwrap().attr("name"), Some("Room & Kitchen"));
        assert_eq!(
            root.child("prop").unwrap().child_text("file"),
            Some("common.a.swf")
        );
    }
}
