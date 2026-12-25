//! Bound the shared storage cost. Only catalog matches go on disk. A hotel
//! change starts a separate cache and capacity always comes from the session.
use super::Offer;
use plugins::prelude::{Clock, Hotel, Storage};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_BYTES: usize = 128 * 1024;
const MAX_ENTRIES: usize = 640;
const HIT_SECONDS: i64 = 6 * 60 * 60;
const MISS_SECONDS: i64 = 10 * 60;

#[derive(Serialize, Deserialize)]
struct Entry {
    checked: i64,
    offer: Option<Offer>,
}

#[derive(Default)]
pub(super) struct Cache {
    file: Option<String>,
    entries: BTreeMap<String, Entry>,
}

impl Cache {
    fn open(&mut self) {
        let file = Hotel.name().map(|name| format!("bc-v1-{name:?}.cache"));
        if self.file != file {
            self.file = file;
            self.entries = self
                .file
                .as_deref()
                .and_then(crate::reader::read_file)
                .filter(|data| data.len() <= MAX_BYTES)
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default();
        }
        let now = Clock.seconds();
        self.entries.retain(|code, entry| {
            let ttl = if entry.offer.is_some() {
                HIT_SECONDS
            } else {
                MISS_SECONDS
            };
            (0..ttl).contains(&now.saturating_sub(entry.checked))
                && entry.offer.as_ref().is_none_or(|o| {
                    &o.class == code
                        && o.page_id > 0
                        && o.offer_id > 0
                        && o.extra.len() + 23 <= (16 << 10)
                })
        });
    }

    pub(super) fn take_matches(
        &mut self,
        wanted: &mut BTreeSet<String>,
        offers: &mut BTreeMap<String, Offer>,
    ) {
        self.open();
        wanted.retain(|code| {
            let Some(entry) = self.entries.get(code) else {
                return true;
            };
            if let Some(offer) = &entry.offer {
                offers.insert(code.clone(), offer.clone());
            }
            false
        });
    }

    pub(super) fn remember(
        &mut self,
        offers: &BTreeMap<String, Offer>,
        missing: &BTreeSet<String>,
        complete: bool,
    ) {
        let checked = Clock.seconds();
        // Keep the original timestamp on hits so reuse never extends the TTL.
        for (code, offer) in offers {
            self.entries.entry(code.clone()).or_insert_with(|| Entry {
                checked,
                offer: Some(offer.clone()),
            });
        }
        if complete {
            for code in missing {
                self.entries.insert(
                    code.clone(),
                    Entry {
                        checked,
                        offer: None,
                    },
                );
            }
        }
        if self.entries.len() > MAX_ENTRIES {
            let mut ages: Vec<_> = self
                .entries
                .iter()
                .map(|(key, entry)| (entry.checked, key.clone()))
                .collect();
            ages.sort_unstable();
            for (_, code) in ages.into_iter().take(self.entries.len() - MAX_ENTRIES) {
                self.entries.remove(&code);
            }
        }
        if let Some(name) = &self.file
            && let Ok(data) = serde_json::to_vec(&self.entries)
            && data.len() <= MAX_BYTES
        {
            // If storage is full, keep using the in-memory results.
            let _ = Storage.write_bytes(name, &data);
        }
    }

    pub(super) fn clear(&mut self) {
        self.open();
        self.entries.clear();
        if let Some(name) = &self.file {
            Storage.delete(name);
        }
    }
}
