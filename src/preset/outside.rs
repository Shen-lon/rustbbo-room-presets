//! External targets are links to existing floor furniture. Keeping them apart
//! from preset IDs lets other G-Presets readers skip them safely.
use super::{Preset, Row};
use plugins::prelude::{Furni, Furniture, Room};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Outside {
    pub room_id: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<OutsideItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub second_items: Vec<OutsideItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OutsideItem {
    /// Zero-based slot in the combined selection list, after any skipped IDs.
    pub index: usize,
    pub furni_id: i32,
    pub class_name: String,
}

impl Outside {
    fn targets(&self) -> impl Iterator<Item = &OutsideItem> {
        self.items.iter().chain(&self.second_items)
    }

    fn count(&self) -> usize {
        self.items.len() + self.second_items.len()
    }
}

impl Preset {
    pub fn forget_outside(&mut self) {
        let w = &mut self.wired;
        for rows in [
            &mut w.effects,
            &mut w.conditions,
            &mut w.triggers,
            &mut w.selectors,
            &mut w.addons,
            &mut w.variables,
        ] {
            for row in rows {
                row.outside = None;
            }
        }
    }

    fn outside(&self) -> impl Iterator<Item = &Outside> {
        let w = &self.wired;
        w.effects
            .iter()
            .chain(&w.conditions)
            .chain(&w.triggers)
            .chain(&w.selectors)
            .chain(&w.addons)
            .chain(&w.variables)
            .filter_map(|row| row.outside.as_ref())
    }

    pub fn outside_count(&self) -> usize {
        self.outside().map(Outside::count).sum()
    }

    pub fn references_outside(&self, id: i32) -> bool {
        self.outside()
            .flat_map(Outside::targets)
            .any(|t| t.furni_id == id)
    }

    pub fn check_outside(&self) -> Result<(), String> {
        check(self.outside())
    }
}

impl Row {
    pub fn check_outside(&self) -> Result<(), String> {
        check(self.outside.iter())
    }

    pub fn validate_outside(&self) -> Result<(), String> {
        let Some(links) = &self.outside else {
            return Ok(());
        };
        let slots_valid = |outside: &[OutsideItem], inside: usize| {
            let total = inside + outside.len();
            outside.windows(2).all(|pair| pair[0].index < pair[1].index)
                && outside.iter().all(|target| {
                    target.index < total
                        && target.furni_id != 0
                        && !target.class_name.is_empty()
                        && !target
                            .class_name
                            .chars()
                            .any(|c| c.is_control() || c.is_whitespace())
                })
        };
        if links.room_id <= 0
            || links.count() == 0
            || !slots_valid(&links.items, self.items.len())
            || !slots_valid(&links.second_items, self.second_items.len())
        {
            return Err(format!(
                "WIRED #{} has invalid outside furniture links.",
                self.wired_id
            ));
        }
        Ok(())
    }
}

fn check<'a>(links: impl Iterator<Item = &'a Outside>) -> Result<(), String> {
    let mut links = links.peekable();
    if links.peek().is_none() {
        return Ok(());
    }
    let room = Room
        .info()
        .ok_or("Enter the original room to use outside furniture links.")?;
    let mut needed = BTreeMap::new();
    for row in links {
        if row.room_id != room.id {
            return Err(format!(
                "These links belong to room {}. Open that room or turn off Keep outside links on the Paste tab.",
                row.room_id
            ));
        }
        for target in row.targets() {
            let id = target.furni_id;
            let code = target.class_name.as_str();
            if needed.insert(id, code).is_some_and(|prev| prev != code) {
                return Err(format!(
                    "Conflicting classes for outside furniture ID {id}."
                ));
            }
        }
    }
    // A large area export can have thousands of distinct links. Check the
    // whole room once in that case, and use direct ID lookups for small sets.
    let matches = |f: &Furni| !f.id.on_wall && f.tile.is_some();
    if needed.len() > 128 {
        for f in Furniture.all() {
            if matches(&f) && needed.get(&f.id.number) == Some(&f.class.code.as_str()) {
                needed.remove(&f.id.number);
            }
        }
    } else {
        needed.retain(|&id, code| {
            !Furniture
                .with_id(id.into())
                .is_some_and(|f| matches(&f) && f.id.number == id && f.class.code == *code)
        });
    }
    if let Some((id, class)) = needed.first_key_value() {
        return Err(format!(
            "Outside furniture {class} (room ID {id}) is missing or changed. Restore it or turn off Keep outside links on the Paste tab."
        ));
    }
    Ok(())
}
