//! A single user-selected tile reserved exclusively for this import's triggers.
use crate::{placement::occupies, preset::Kind};
use plugins::prelude::*;
use std::collections::BTreeSet;

pub(crate) struct Staging {
    pub tile: Tile,
    pub parked: BTreeSet<i32>,
    dirty: bool,
    check_footprints: bool,
}

impl Staging {
    pub fn new(tile: Tile) -> Self {
        Self {
            tile,
            parked: BTreeSet::new(),
            dirty: true,
            check_footprints: true,
        }
    }

    pub fn changed(&mut self, f: &Furni) {
        if self.parked.contains(&f.id.number) || occupies(f, self.tile) {
            self.dirty = true;
            self.check_footprints |= f.tile != Some(self.tile);
        }
    }

    // The host's near(..., 0) only returns anchors. Check for overhanging
    // furniture at selection, confirmation and after relevant room changes.
    pub fn check(&mut self, force: bool) -> Result<(), String> {
        if !self.dirty && !force {
            return Ok(());
        }
        let t = self.tile;
        if self.parked.is_empty() {
            let floor = Room
                .floor_height(t)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or("Choose a trigger tile on the floor.")?;
            if Room.height(t) != Some(floor) {
                return Err("Choose an empty trigger tile with no furniture underneath.".into());
            }
        }
        let here = Furniture.near(t, 0);
        if here.len() != self.parked.len()
            || here.iter().any(|f| {
                !self.parked.contains(&f.id.number)
                    || f.tile != Some(t)
                    || Kind::from_code(&f.class.code) != Some(Kind::Trigger)
            })
            || (self.check_footprints
                && Furniture
                    .all()
                    .iter()
                    .any(|f| !self.parked.contains(&f.id.number) && occupies(f, t)))
        {
            return Err(format!(
                "Keep the trigger tile ({}, {}) empty except for the triggers parked by this import. Check for moved items.",
                t.x, t.y
            ));
        }
        self.dirty = false;
        self.check_footprints = false;
        Ok(())
    }
}
