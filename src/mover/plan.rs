//! A move plan is also the preview. It never writes to the room.
use super::{Selection, terrain::Terrain};
use crate::placement;
use plugins::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Offset {
    pub x: i32,
    pub y: i32,
    pub cm: i32,
    pub stack: bool,
    pub flat: bool,
}

impl Offset {
    pub fn to(self, t: Tile) -> Tile {
        (t.x + self.x, t.y + self.y).into()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Step {
    pub id: FurniId,
    pub tile: Tile,
    pub height: f32,
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Plan {
    pub moves: Vec<Step>,
    pub blocked: BTreeMap<FurniId, &'static str>,
}

pub(super) fn footprint(f: &Furni, tile: Tile) -> impl Iterator<Item = Tile> {
    let (w, h) = placement::dimensions(&f.class, f.direction);
    (tile.x..tile.x + w).flat_map(move |x| (tile.y..tile.y + h).map(move |y| Tile { x, y }))
}

#[derive(Clone, Copy)]
struct Surface {
    top: f32,
    blocked: bool,
}

struct Board<'a> {
    terrain: &'a Terrain,
    // At a vacated square use only the furniture staying behind.
    from: BTreeMap<Tile, Vec<FurniId>>,
    under: BTreeMap<Tile, Surface>,
    moved: BTreeSet<FurniId>,
    placed: BTreeMap<Tile, Surface>,
    floor: BTreeMap<Tile, Option<f32>>,
    sizes: BTreeMap<String, Option<f32>>,
    door: Option<Tile>,
    reads: usize,
}

impl<'a> Board<'a> {
    fn floor(&mut self, t: Tile) -> Option<f32> {
        if let Some(value) = self.floor.get(&t) {
            return *value;
        }
        // Bound plugin calls even for a selection of oversized floor panels.
        if self.reads >= 3800 {
            return None;
        }
        self.reads += 1;
        let z = Room.floor_height(t).filter(|z| z.is_finite() && *z >= 0.0);
        self.floor.insert(t, z);
        z
    }

    fn height(&mut self, f: &Furni) -> Option<f32> {
        if let Some(value) = self.sizes.get(&f.class.code) {
            return *value;
        }
        if self.sizes.len() >= 700 {
            return None;
        }
        let h = f
            .class
            .shape()
            .map(|s| s.height)
            .filter(|z| z.is_finite() && *z >= 0.0);
        self.sizes.insert(f.class.code.clone(), h);
        h
    }

    fn new(
        selected: &Selection,
        all: &[Furni],
        terrain: &'a Terrain,
        door: Option<Tile>,
    ) -> Result<Self, String> {
        let mut b = Self {
            terrain,
            from: BTreeMap::new(),
            under: BTreeMap::new(),
            moved: BTreeSet::new(),
            placed: BTreeMap::new(),
            floor: BTreeMap::new(),
            sizes: BTreeMap::new(),
            door,
            reads: 0,
        };
        let mut cells = 0;
        for f in selected.values() {
            for at in footprint(f, f.tile.unwrap()) {
                cells += 1;
                if cells > 3000 {
                    return Err("Select a smaller area to preview all the tiles.".into());
                }
                b.from.entry(at).or_default().push(f.id);
            }
        }
        for f in all {
            let Some(t) = f
                .tile
                .filter(|_| !f.id.on_wall && !selected.contains_key(&f.id))
            else {
                continue;
            };
            for at in footprint(f, t) {
                if !b.from.contains_key(&at)
                    && (terrain.known() || !(f.class.can_sit || f.class.can_lie))
                {
                    continue;
                }
                let h = b.height(f);
                let top = f.height + h.unwrap_or_default();
                if b.under.get(&at).is_none_or(|s| top >= s.top) {
                    b.under.insert(
                        at,
                        Surface {
                            top,
                            blocked: h.is_none() || f.class.can_sit || f.class.can_lie,
                        },
                    );
                }
            }
        }
        Ok(b)
    }

    fn surface(&self, t: Tile, floor: f32, id: FurniId) -> Result<f32, &'static str> {
        let surface = if let Some(s) = self.placed.get(&t) {
            *s
        } else if let Some(previous) = self.from.get(&t) {
            if previous
                .iter()
                .any(|other| *other != id && !self.moved.contains(other))
            {
                return Err("Another selected item still occupies the destination.");
            }
            self.under.get(&t).copied().unwrap_or(Surface {
                top: floor,
                blocked: false,
            })
        } else {
            let top = Room
                .height(t)
                .filter(|z| z.is_finite() && *z >= 0.0)
                .ok_or("No usable surface here.")?;
            let blocked = self.terrain.blocked(t).unwrap_or_else(|| {
                self.under
                    .get(&t)
                    .is_some_and(|s| s.blocked && placement::at_height(s.top, top))
            });
            Surface { top, blocked }
        };
        if surface.blocked {
            return Err("This surface does not allow stacking.");
        }
        Ok(surface.top.max(floor))
    }

    fn landing(
        &mut self,
        f: &Furni,
        to: Tile,
        options: Offset,
        base: f32,
        helper: Option<&Furni>,
    ) -> Result<f32, &'static str> {
        let mut natural = None;
        for t in footprint(f, to) {
            let floor = self
                .floor(t)
                .ok_or("Part of the item would be off the floor.")?;
            if self.door == Some(t) {
                return Err("The doorway needs to stay clear.");
            }
            if options.stack {
                if helper.is_some_and(|h| placement::occupies(h, t)) {
                    return Err("Keep the stack tile's home clear.");
                }
            } else {
                let top = self.surface(t, floor, f.id)?;
                if natural.is_some_and(|z: f32| (z - top).abs() > 0.01) {
                    return Err("The surface is uneven.");
                }
                natural = Some(top);
            }
        }
        if !options.stack {
            return natural.ok_or("No floor at this location.");
        }
        let z = if options.flat { base } else { f.height };
        let z = ((z * 100.0).round() + options.cm as f32) / 100.0;
        if !(0.0..=80.0).contains(&z) {
            return Err("Height must be between 0 and 80.");
        }
        if let Some(h) = helper
            && !placement::can_cover(to, h, placement::dimensions(&f.class, f.direction), |p| {
                self.floor(p)
            })
        {
            return Err("The stack tile cannot cover this footprint.");
        }
        Ok(z)
    }
}

pub(super) fn build(
    selected: &Selection,
    all: &[Furni],
    options: Offset,
    helper: Option<&Furni>,
    terrain: &Terrain,
    door: Option<Tile>,
) -> Result<Plan, String> {
    let mut result = Plan::default();
    let mut board = Board::new(selected, all, terrain, door)?;
    let base = selected
        .values()
        .map(|f| f.height)
        .fold(f32::INFINITY, f32::min);
    let mut order: Vec<_> = selected.values().collect();
    // Translate the leading edge first. A group can slide one tile into its
    // old footprint. At the same anchor, rebuild from the bottom up.
    let lead = |f: &Furni| {
        let a = f.tile.unwrap();
        a.x * options.x + a.y * options.y
    };
    order.sort_by(|a, b| {
        lead(b)
            .cmp(&lead(a))
            .then(a.tile.cmp(&b.tile))
            .then_with(|| a.height.total_cmp(&b.height))
            .then(a.id.cmp(&b.id))
    });
    let mut common = None;
    for f in order {
        let from = f.tile.unwrap();
        let tile = options.to(from);
        if tile == from && !options.stack {
            continue;
        }
        let height = match board.landing(f, tile, options, base, helper) {
            Ok(z) => z,
            Err(why) => {
                result.blocked.insert(f.id, why);
                continue;
            }
        };
        if tile == from && placement::at_height(f.height, height) {
            continue;
        }
        if !options.stack {
            // The height map is authoritative for the room as it is now.
            // Predict the new surface from the class and this piece's old top.
            let model = board.height(f);
            let top = height + model.unwrap_or_default();
            if top > 80.01 {
                result.blocked.insert(f.id, "The stack would be too high.");
                continue;
            }
            if options.flat && !placement::at_height(*common.get_or_insert(height), height) {
                result
                    .blocked
                    .insert(f.id, "A stack tile is needed to flatten this item.");
                continue;
            }
            let on_top = model.is_some_and(|h| {
                Room.height(from)
                    .is_some_and(|v| placement::at_height(v, f.height + h))
            });
            let blocked = model.is_none()
                || (if on_top { terrain.blocked(from) } else { None })
                    .unwrap_or(f.class.can_sit || f.class.can_lie);
            for t in footprint(f, tile) {
                board.placed.insert(t, Surface { top, blocked });
            }
        }
        board.moved.insert(f.id);
        result.moves.push(Step {
            id: f.id,
            tile,
            height,
        });
    }
    if board.reads >= 3800 {
        return Err("Select a smaller group or a smaller stack tile.".into());
    }
    Ok(result)
}
