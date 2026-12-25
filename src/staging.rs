//! Same-height staging. A Magic Tile lets all triggers share one square.
//! With natural stacking, each trigger needs its own level square.
use crate::{
    placement::{at_height, dimensions, is_helper, occupies},
    preset::Kind,
};
use plugins::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub(crate) struct Staging {
    pub tiles: Vec<Tile>,
    pub height: f32,
    cells: BTreeSet<Tile>,
    parked: BTreeMap<i32, (Tile, Direction)>,
    next: usize,
    dirty: bool,
    check_footprints: bool,
}

impl Staging {
    pub fn new(tiles: Vec<Tile>, height: f32) -> Self {
        Self {
            cells: tiles.iter().copied().collect(),
            tiles,
            height,
            parked: BTreeMap::new(),
            next: 0,
            dirty: true,
            check_footprints: true,
        }
    }

    pub fn contains(&self, t: Tile) -> bool {
        self.cells.contains(&t)
    }

    fn overlaps(&self, f: &Furni) -> bool {
        let Some(at) = f.tile.filter(|_| !f.id.on_wall) else {
            return false;
        };
        let (w, h) = dimensions(&f.class, f.direction);
        let end = Tile {
            x: at.x.saturating_add(w - 1),
            y: at.y.saturating_add(h - 1),
        };
        self.cells.range(at..=end).any(|&t| occupies(f, t))
    }

    pub fn anchor(&self) -> Option<Tile> {
        self.tiles.first().copied()
    }

    pub fn count(&self) -> usize {
        self.parked.len()
    }

    pub fn next_slot(&self) -> Result<Tile, String> {
        let index = if self.tiles.len() == 1 { 0 } else { self.next };
        self.tiles
            .get(index)
            .copied()
            .ok_or_else(|| "The empty area has no free space left for another trigger.".into())
    }

    pub fn confirm(&mut self, id: i32, direction: Direction) -> Result<(), String> {
        let tile = self.next_slot()?;
        self.parked.insert(id, (tile, direction));
        self.next += 1;
        self.dirty = true;
        Ok(())
    }

    pub fn slot(&self, id: i32) -> Result<Tile, String> {
        self.parked
            .get(&id)
            .map(|p| p.0)
            .ok_or_else(|| format!("Trigger {id} has no confirmed place in the staging area."))
    }

    pub fn release(&mut self, id: i32) {
        self.parked.remove(&id);
        self.dirty = true;
    }

    pub fn changed(&mut self, f: &Furni) {
        if self.parked.contains_key(&f.id.number) || self.overlaps(f) {
            self.dirty = true;
            if f.tile.is_none_or(|t| !self.contains(t)) {
                self.check_footprints = true;
            }
        }
    }

    pub fn check(&mut self, force: bool) -> Result<(), String> {
        self.verify(force, None)
    }

    // The helper may be covering the shared square while we await its
    // movement and altitude, but it must leave before any WIRED is saved.
    pub fn preparing(&mut self, helper: Option<FurniId>) -> Result<(), String> {
        self.verify(true, helper)
    }

    fn verify(&mut self, force: bool, helper: Option<FurniId>) -> Result<(), String> {
        if !self.dirty && !force {
            return Ok(());
        }
        let first = self.anchor().ok_or("Choose an empty area on the floor.")?;
        if self.cells.len() != self.tiles.len() || !self.height.is_finite() || self.height < 0.0 {
            return Err("Choose distinct empty squares at one floor height.".into());
        }
        let problem = || {
            format!(
                "Check the area at ({}, {}). Keep only the parked triggers there at Z {:.2}, in their original positions and rotations.",
                first.x, first.y, self.height
            )
        };
        let allowed = |f: &Furni| Some(f.id) == helper && is_helper(f);
        let mut seen = BTreeSet::new();
        let mut inspect = |f: &Furni| -> Result<(), String> {
            if allowed(f) {
                return Ok(());
            }
            if f.id.on_wall
                || self.parked.get(&f.id.number).copied() != f.tile.map(|t| (t, f.direction))
                || Kind::from_code(&f.class.code) != Some(Kind::Trigger)
                || !at_height(f.height, self.height)
                || !seen.insert(f.id.number)
            {
                return Err(problem());
            }
            Ok(())
        };

        // For very large selections scan the room once instead of issuing
        // thousands of near() calls in each timer callback.
        let large = self.tiles.len() > 256;
        if large || self.check_footprints {
            for f in Furniture.all() {
                if f.id.on_wall || allowed(&f) {
                    continue;
                }
                if self.parked.contains_key(&f.id.number) {
                    if large {
                        inspect(&f)?;
                    }
                } else if self.overlaps(&f) {
                    return Err(problem());
                }
            }
        }
        for (i, &t) in self.tiles.iter().enumerate() {
            if large && i != self.next {
                continue;
            }
            if i >= self.next
                && (Room.floor_height(t) != Some(self.height)
                    || Room.height(t) != Some(self.height))
            {
                return Err(
                    "Choose an empty area on a single level with no furniture underneath.".into(),
                );
            }
            if !large {
                for f in Furniture.near(t, 0) {
                    if f.tile != Some(t) {
                        return Err(problem());
                    }
                    inspect(&f)?;
                }
            }
        }
        if seen.len() != self.parked.len() {
            return Err(problem());
        }
        self.dirty = false;
        self.check_footprints = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RoomPresets;
    use plugins::testing::Client;

    fn trigger(id: i32, tile: Tile) -> Furni {
        Furni {
            id: id.into(),
            tile: Some(tile),
            class: FurniClass {
                code: "wf_trg_periodically".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn the_only_helper_allowed_on_the_stack_must_leave_before_saving() {
        let mut c = Client::with(RoomPresets::default());
        let t = (4, 3).into();
        let mut stage = Staging::new(vec![t], 0.0);
        stage.check(true).unwrap();
        let mut first = trigger(7, t);
        stage.confirm(7, Direction::North).unwrap();
        let mut helper = trigger(10, t);
        helper.class.code = "tile_stackmagic".into();
        c.when(|| Furniture.near(t, 0), vec![first.clone(), helper.clone()]);
        assert!(stage.preparing(Some(11.into())).is_err());
        stage.preparing(Some(helper.id)).unwrap();
        assert!(stage.check(true).is_err());
        first.height = 0.65;
        c.when(|| Furniture.near(t, 0), vec![first.clone()]);
        assert!(stage.check(true).is_err());
        first.height = 0.0;
        first.direction = Direction::East;
        c.when(|| Furniture.near(t, 0), vec![first.clone()]);
        assert!(stage.check(true).is_err());
        first.direction = Direction::North;
        c.when(|| Furniture.near(t, 0), vec![first, trigger(8, t)]);
        stage.confirm(8, Direction::North).unwrap();
        stage.check(true).unwrap();
    }

    #[test]
    fn large_staging_area_checks_overhangs_and_confirms_ids_in_their_actual_slots() {
        let mut c = Client::with(RoomPresets::default());
        let slots = (0..257).map(|i| (i / 17 + 1, i % 17 + 1).into()).collect();
        let mut stage = Staging::new(slots, 0.0);
        let mut rug = trigger(10, (0, 3).into());
        rug.class.code = "rug".into();
        rug.class.width = 2;
        c.when(|| Furniture.all(), vec![rug]);
        assert!(stage.check(true).is_err());
        c.when(|| Furniture.all(), vec![]);
        stage.check(true).unwrap();
        let first = trigger(11, stage.next_slot().unwrap());
        stage.confirm(11, Direction::North).unwrap();
        assert!(stage.check(true).is_err());
        c.when(
            || Furniture.all(),
            vec![trigger(11, stage.next_slot().unwrap())],
        );
        assert!(stage.check(true).is_err());
        c.when(|| Furniture.all(), vec![first]);
        stage.check(true).unwrap();
    }
}
