//! Parse arrays one record at a time. Full-room presets can exceed the
//! plugin host's per-event instruction limit with a single from_slice call.
use crate::preset::Preset;
use serde::de::{DeserializeOwned, IgnoredAny};
use std::collections::BTreeSet;

/// Equivalent to Storage.read_bytes with bulk postcard deserialization.
/// The generic Vec<u8> visitor alone exhausted a 60M-instruction event on
/// the 1.36 MB SIA file. The request, permissions and host are unchanged.
pub fn read_file(name: &str) -> Option<Vec<u8>> {
    let storage = plugins::api::Area::Storage;
    let method = storage
        .entries()
        .iter()
        .position(|m| m.name == "read_bytes" && m.permission.is_none())?;
    let bytes: Option<serde_bytes::ByteBuf> = plugins::guest::request::<
        plugins::permission::gates::Free,
        _,
        _,
    >(&(storage, method as u32, name));
    bytes.map(serde_bytes::ByteBuf::into_vec)
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Room,
    Wired,
}

pub(crate) struct Reader {
    bytes: Vec<u8>,
    at: usize,
    section: Section,
    field: Option<String>,
    first: bool,
    seen: BTreeSet<String>,
    pub preset: Preset,
}

impl Reader {
    pub fn new(bytes: Vec<u8>) -> Result<Self, String> {
        let at = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
            3
        } else {
            0
        };
        let mut r = Self {
            bytes,
            at,
            section: Section::Room,
            field: None,
            first: true,
            seen: BTreeSet::new(),
            preset: Preset::default(),
        };
        r.require(b'{')?;
        Ok(r)
    }
    pub fn fraction(&self) -> f32 {
        self.at as f32 / self.bytes.len() as f32
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    fn take(&mut self, c: u8) -> bool {
        while matches!(self.bytes.get(self.at), Some(b'\r' | b'\n' | b' ' | b'\t')) {
            self.at += 1
        }
        if self.bytes.get(self.at) == Some(&c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn require(&mut self, c: u8) -> Result<(), String> {
        if self.take(c) {
            Ok(())
        } else {
            Err(format!(
                "Invalid JSON near byte {}. Expected '{}'.",
                self.at, c as char
            ))
        }
    }

    fn value<T: DeserializeOwned>(&mut self) -> Result<T, String> {
        let mut decoder =
            serde_json::Deserializer::from_slice(&self.bytes[self.at..]).into_iter::<T>();
        let v = decoder
            .next()
            .ok_or("This file ends partway through an item.")?
            .map_err(|e| {
                format!(
                    "Invalid {} near byte {}. {e}",
                    self.field.as_deref().unwrap_or("file"),
                    self.at
                )
            })?;
        self.at += decoder.byte_offset();
        Ok(v)
    }

    fn member(&mut self) -> Result<(), String> {
        let key = self.value::<String>()?;
        self.require(b':')?;
        let wired = self.section == Section::Wired;
        if !self.seen.insert(format!("{wired}.{key}")) {
            return Err(format!("Duplicate JSON field {key}."));
        }
        match (wired, key.as_str()) {
            (false, "wired") => {
                self.require(b'{')?;
                self.section = Section::Wired;
                self.first = true;
            }
            (true, "variables_map") => {
                self.preset.wired.variables_map = self.value()?;
            }
            (false, "furni" | "bindings" | "adsBackgrounds" | "recolorables")
            | (
                true,
                "effects" | "conditions" | "triggers" | "addons" | "selectors" | "variables",
            ) => {
                self.require(b'[')?;
                self.field = Some(key);
                self.first = true;
            }
            _ => {
                self.value::<IgnoredAny>()?;
            }
        }
        Ok(())
    }

    fn row(&mut self) -> Result<(), String> {
        macro_rules! read_row {
            ($dest:expr) => {{
                let row = self.value()?;
                $dest.push(row);
            }};
        }
        match self.field.as_deref() {
            Some("furni") => read_row!(self.preset.furni),
            Some("bindings") => read_row!(self.preset.bindings),
            Some("adsBackgrounds") => read_row!(self.preset.ads),
            Some("recolorables") => read_row!(self.preset.recolorables),
            Some("effects") => read_row!(self.preset.wired.effects),
            Some("conditions") => read_row!(self.preset.wired.conditions),
            Some("triggers") => read_row!(self.preset.wired.triggers),
            Some("addons") => read_row!(self.preset.wired.addons),
            Some("selectors") => read_row!(self.preset.wired.selectors),
            Some("variables") => read_row!(self.preset.wired.variables),
            _ => return Err("Unknown file section.".into()),
        }
        Ok(())
    }

    pub fn batch(&mut self) -> Result<bool, String> {
        let end = self.at + 48 * 1024;
        for _ in 0..180 {
            if self.at >= end {
                break;
            }
            if self.field.is_some() {
                if self.take(b']') {
                    self.field = None;
                    self.first = false;
                    continue;
                }
                if !self.first {
                    self.require(b',')?
                }
                self.row()?;
                self.first = false;
            } else if self.take(b'}') {
                if self.section == Section::Wired {
                    self.section = Section::Room;
                    self.first = false;
                    continue;
                }
                if !self.bytes[self.at..]
                    .iter()
                    .all(|c| matches!(c, b'\r' | b'\n' | b'\t' | b' '))
                {
                    return Err("Unexpected data at the end of the file.".into());
                }
                if self.preset.furni.is_empty() {
                    return Err("No floor furniture in this save.".into());
                }
                return Ok(true);
            } else {
                if !self.first {
                    self.require(b',')?
                }
                self.first = false;
                self.member()?;
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bulk_reader_matches_sdk_storage_bytes() {
        use plugins::{prelude::Storage, testing::Client};
        let mut client = Client::with(crate::RoomPresets::default());
        let all: Vec<u8> = (0..=255).cycle().take(4096).collect();
        client.when(|| Storage.read_bytes("preset.json"), Some(all.clone()));
        assert_eq!(read_file("preset.json"), Some(all));
        assert!(read_file("missing.json").is_none());
    }
    #[test]
    fn large_arrays_resume_and_match_serde() {
        let records = (1..=2300)
            .map(|id| {
                format!(r#"{{"id":{id},"className":"lamp","location":{{"x":1,"y":0,"z":0.1}}}}"#)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let json = format!(
            r#"{{"furni":[{records}],"unknown":{{"other":[]}},"wired":{{"variables_map":{{"a":"3"}},"effects":[]}},"bindings":[]}}"#
        );
        let mut r = Reader::new(format!("\u{feff}{json}").into_bytes()).unwrap();
        assert!(!r.batch().unwrap());
        while !r.batch().unwrap() {}
        let expected: Preset = serde_json::from_str(&json).unwrap();
        assert_eq!(
            serde_json::to_value(expected).unwrap(),
            serde_json::to_value(r.preset).unwrap()
        );
    }
    #[test]
    fn malformed_arrays_not_partially_accepted() {
        for value in [
            r#"{"furni":[{}]}"#,
            r#"{"furni":[],"furni":[]}"#,
            r#"{"wired":[]}"#,
            r#"{"furni":[1,]}"#,
            r#"{"furni":[],"bindings":[}"#,
        ] {
            let mut r = Reader::new(value.as_bytes().to_vec()).unwrap();
            assert!(r.batch().is_err());
        }
    }
}
