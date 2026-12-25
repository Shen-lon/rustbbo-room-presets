//! Passive floor-object metadata missing from the plugin's Furni snapshot.
//! See Rustbbo 354807ed, crates/proto/src/messages/objects.rs. No owner
//! records, names, scoreboard entries or unrelated item text are retained.

use plugins::prelude::Incoming;
use std::collections::BTreeMap;

const MAX_BODY: usize = 256 * 1024;
const UNIQUE_SERIAL: i32 = 0x100;

#[derive(Clone, Debug, Default)]
pub(crate) struct Detail {
    pub id: i32,
    pub usage_policy: i32,
    pub values: BTreeMap<String, String>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let Some((head, tail)) = self.0.split_at_checked(n) else {
            return Err(format!(
                "Truncated furniture field: need {n} bytes, have {}",
                self.0.len()
            ));
        };
        self.0 = tail;
        Ok(head)
    }

    fn int(&mut self) -> Result<i32, String> {
        let bytes = self
            .take(4)?
            .try_into()
            .map_err(|_| "Invalid furniture integer")?;
        Ok(i32::from_be_bytes(bytes))
    }

    fn text(&mut self) -> Result<&'a str, String> {
        let bytes = self
            .take(2)?
            .try_into()
            .map_err(|_| "Invalid furniture string length")?;
        let n = usize::from(u16::from_be_bytes(bytes));
        std::str::from_utf8(self.take(n)?).map_err(|_| "Invalid UTF-8 in furniture string".into())
    }

    fn count(&mut self, min_width: usize) -> Result<usize, String> {
        let n = usize::try_from(self.int()?).map_err(|_| "Negative furniture count")?;
        if n > self.0.len() / min_width {
            return Err("Furniture count exceeds remaining body".into());
        }
        Ok(n)
    }

    fn skip_names(&mut self) -> Result<(), String> {
        for _ in 0..self.count(2)? {
            self.text()?;
        }
        Ok(())
    }

    fn values(&mut self) -> Result<BTreeMap<String, String>, String> {
        let word = self.int()?;
        let kind = word & 0xff;
        let mut values = BTreeMap::new();
        match kind {
            0 => {
                self.text()?; // legacy state, already exposed on Furni
            }
            1 => {
                for _ in 0..self.count(4)? {
                    let key = self.text()?;
                    let value = self.text()?;
                    if matches!(
                        key,
                        "state"
                            | "imageUrl"
                            | "clickUrl"
                            | "offsetX"
                            | "offsetY"
                            | "offsetZ"
                            | "r"
                            | "g"
                            | "b"
                    ) {
                        values.insert(key.to_owned(), value.to_owned());
                    }
                }
            }
            2 => self.skip_names()?, // string array
            3 => {
                self.text()?;
                self.int()?; // vote result
            }
            4 => {} // empty data
            5 => {
                let count = self.count(4)?;
                self.take(count * 4)?;
            }
            6 => {
                self.text()?;
                self.take(8)?; // score type, clear type
                for _ in 0..self.count(8)? {
                    self.int()?;
                    self.skip_names()?;
                }
            }
            7 => {
                self.text()?;
                self.take(8)?; // hits and target
            }
            _ => return Err(format!("Unknown furniture data type {kind}")),
        }
        if kind != 6 && word & UNIQUE_SERIAL != 0 {
            self.take(8)?; // unique serial number and series
        }
        Ok(values)
    }

    fn object(&mut self) -> Result<Detail, String> {
        let id = self.int()?;
        let type_id = self.int()?;
        self.take(12)?; // x, y, direction
        self.text()?; // z
        self.text()?; // size z
        self.int()?; // extra
        let values = self.values()?;
        self.int()?; // expiry
        let usage_policy = self.int()?;
        self.int()?; // owner ID
        if type_id < 0 {
            self.text()?; // static class
        }
        Ok(Detail {
            id,
            usage_policy,
            values,
        })
    }
}

/// One full PacketIn body. Merge successful batches by ID, as Objects can
/// arrive in multiple batches. A malformed batch yields no partial results.
pub(crate) fn details(name: Incoming, bytes: &[u8]) -> Result<Vec<Detail>, String> {
    if bytes.len() > MAX_BODY {
        return Err("Furniture body exceeds the protocol size limit".into());
    }
    let mut r = Reader(bytes);
    let result = match name {
        Incoming::Objects => {
            for _ in 0..r.count(6)? {
                r.int()?;
                r.text()?;
            }
            // The shortest floor record has empty z strings and type 4 data.
            let count = r.count(44)?;
            (0..count)
                .map(|_| r.object())
                .collect::<Result<Vec<_>, _>>()?
        }
        Incoming::ObjectAdd => {
            let one = r.object()?;
            r.text()?; // owner name appended only on add
            vec![one]
        }
        Incoming::ObjectUpdate => vec![r.object()?],
        _ => return Err(format!("{name:?} is not a floor object event")),
    };
    if !r.0.is_empty() {
        return Err(format!("Unexpected {} trailing furniture bytes", r.0.len()));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Incoming::{ObjectAdd, ObjectUpdate, Objects};

    fn ints(b: &mut Vec<u8>, values: &[i32]) {
        for value in values {
            b.extend_from_slice(&value.to_be_bytes());
        }
    }

    fn text(b: &mut Vec<u8>, s: &str) {
        b.extend_from_slice(&(s.len() as u16).to_be_bytes());
        b.extend_from_slice(s.as_bytes());
    }

    fn start(b: &mut Vec<u8>, id: i32, type_id: i32, word: i32) {
        ints(b, &[id, type_id, 10, 11, 2]);
        text(b, "2.5");
        text(b, "0.5");
        ints(b, &[-1, word]);
    }

    fn batch() -> Vec<u8> {
        let mut b = Vec::new();
        ints(&mut b, &[1, 2001]);
        text(&mut b, "Owner");
        ints(&mut b, &[8]);
        for kind in 0..8 {
            start(&mut b, kind + 100, 123, kind | UNIQUE_SERIAL);
            match kind {
                0 => text(&mut b, "0"),
                1 => {
                    ints(&mut b, &[5]);
                    for (k, v) in [
                        ("r", "255"),
                        ("g", "12"),
                        ("b", "30"),
                        ("state", "0"),
                        ("owner", "ignored"),
                    ] {
                        text(&mut b, k);
                        text(&mut b, v);
                    }
                }
                2 => {
                    ints(&mut b, &[2]);
                    text(&mut b, "one");
                    text(&mut b, "two");
                }
                3 => {
                    text(&mut b, "1");
                    ints(&mut b, &[22]);
                }
                4 => {}
                5 => ints(&mut b, &[2, -1, 130]),
                6 => {
                    text(&mut b, "0");
                    ints(&mut b, &[1, 2, 1, 900, 1]);
                    text(&mut b, "Winner");
                }
                7 => {
                    text(&mut b, "3");
                    ints(&mut b, &[4, 9]);
                }
                _ => unreachable!(),
            }
            if kind != 6 {
                ints(&mut b, &[15, 250]);
            }
            ints(&mut b, &[-1, kind % 3, 2001]);
        }
        b
    }

    #[test]
    fn all_data_types_stay_aligned_and_do_not_keep_owner_metadata() {
        let rows = details(Objects, &batch()).unwrap();
        assert_eq!(rows.len(), 8);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.id, 100 + i as i32);
            assert_eq!(row.usage_policy, i as i32 % 3);
            if i == 1 {
                assert_eq!(row.values.len(), 4);
                assert_eq!(row.values["r"], "255");
                assert_eq!(row.values["g"], "12");
                assert_eq!(row.values["b"], "30");
                assert_eq!(row.values["state"], "0");
            } else {
                assert!(row.values.is_empty());
            }
        }
    }

    #[test]
    fn static_items_and_branding_read_in_updates_and_adds() {
        let mut b = Vec::new();
        start(&mut b, 7, -1, 1);
        ints(&mut b, &[2]);
        text(&mut b, "imageUrl");
        text(&mut b, "https://example.test/a.png");
        text(&mut b, "offsetZ");
        text(&mut b, "-4");
        ints(&mut b, &[-1, 2, 123]);
        text(&mut b, "ads_background");
        let update = details(ObjectUpdate, &b).unwrap();
        assert_eq!(update[0].values["offsetZ"], "-4");
        assert!(details(ObjectAdd, &b).is_err());
        text(&mut b, "Owner");
        let add = details(ObjectAdd, &b).unwrap();
        assert_eq!(add[0].values, update[0].values);
        assert_eq!(add[0].values["imageUrl"], "https://example.test/a.png");
        assert!(details(ObjectUpdate, &b).is_err());
    }

    #[test]
    fn bounded_on_corrupt_batches_and_unknown_formats() {
        let b = batch();
        for n in 0..b.len() {
            assert!(details(Objects, &b[..n]).is_err(), "prefix {n}");
        }
        assert!(details(Objects, &vec![0; MAX_BODY + 1]).is_err());
        for n in [-1, i32::MAX] {
            let mut bad = Vec::new();
            ints(&mut bad, &[0, n]);
            assert!(details(Objects, &bad).is_err());
        }
        let mut bad = Vec::new();
        start(&mut bad, 5, 6, 8);
        ints(&mut bad, &[0, 0, 0]);
        assert!(details(ObjectUpdate, &bad).is_err());
    }
}
