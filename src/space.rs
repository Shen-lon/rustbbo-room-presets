//! A single click reserves a level area for triggers and a spare stack tile.
use crate::{area::Area, placement, staging::Staging, supply::Options};
use plugins::prelude::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) struct Space {
    pub staging: Option<Staging>,
    pub spare: Option<Tile>,
}

fn occupied_tiles(room: &RoomInfo) -> BTreeSet<Tile> {
    let mut occupied = BTreeSet::new();
    for item in Furniture.all() {
        let Some(t) = item.tile.filter(|_| !item.id.on_wall) else {
            continue;
        };
        let (w, h) = placement::dimensions(&item.class, item.direction);
        for x in t.x.max(0)..t.x.saturating_add(w).min(room.width) {
            for y in t.y.max(0)..t.y.saturating_add(h).min(room.length) {
                occupied.insert(Tile { x, y });
            }
        }
    }
    occupied
}

impl Space {
    /// Pick the nearest empty, level footprint. Reuse the room snapshot for
    /// the entire search, including rugs and rotated pieces that overhang it.
    pub fn spare(
        room: &RoomInfo,
        near: Tile,
        code: &str,
        reserved: impl Fn(Tile) -> bool,
    ) -> Option<Tile> {
        let (w, h) = placement::stack_size(code)?;
        let occupied = occupied_tiles(room);
        let mut available: Vec<_> = Room
            .tiles()
            .into_iter()
            .filter(|&t| Some(t) != room.door && !reserved(t) && !occupied.contains(&t))
            .collect();
        available.sort_unstable_by_key(|t| ((t.x - near.x).abs() + (t.y - near.y).abs(), t.y, t.x));
        let floor: BTreeSet<_> = available.iter().copied().collect();
        let mut levels = BTreeMap::new();
        let mut level = |tile| {
            *levels.entry(tile).or_insert_with(|| {
                Room.floor_height(tile)
                    .filter(|z| z.is_finite() && *z >= 0.0 && Room.height(tile) == Some(*z))
            })
        };
        available.into_iter().find(|&at| {
            if at.x + w > room.width || at.y + h > room.length {
                return false;
            }
            let cells =
                || (at.x..at.x + w).flat_map(|x| (at.y..at.y + h).map(move |y| Tile { x, y }));
            if !cells().all(|t| floor.contains(&t)) {
                return false;
            }
            let Some(z) = level(at) else {
                return false;
            };
            cells().all(|t| level(t) == Some(z))
        })
    }

    pub fn find(
        room: &RoomInfo,
        start: Tile,
        triggers: usize,
        options: Options,
        reserved: impl Fn(Tile) -> bool,
    ) -> Result<Self, String> {
        Area::between(start, start).validate(room)?;
        let level = Room
            .floor_height(start)
            .filter(|z| z.is_finite() && *z >= 0.0)
            .ok_or("Choose a clear, level tile.")?;
        let occupied = occupied_tiles(room);
        let free = |t: Tile| {
            t.x >= 0
                && t.y >= 0
                && t.x < room.width
                && t.y < room.length
                && !reserved(t)
                && !occupied.contains(&t)
                && Room.floor_height(t) == Some(level)
                && Room.height(t) == Some(level)
                && Furniture.near(t, 0).is_empty()
        };
        if !free(start) {
            return Err(
                "Choose a clear spot outside the layout and its snapshot positions.".into(),
            );
        }
        let mut staging = None;
        if triggers > 0 {
            let count = if options.stack.is_some() { 1 } else { triggers };
            let mut cells = vec![start];
            let mut queue = VecDeque::from([start]);
            let mut checked = BTreeSet::from([start]);
            // Bound synchronous room lookups well below the SDK's per-event limit.
            'search: while cells.len() < count {
                let Some(t) = queue.pop_front() else { break };
                for next in [
                    (t.x + 1, t.y),
                    (t.x, t.y + 1),
                    (t.x - 1, t.y),
                    (t.x, t.y - 1),
                ]
                .map(Tile::from)
                {
                    if checked.len() >= 2400 {
                        break 'search;
                    }
                    if checked.insert(next) && free(next) {
                        cells.push(next);
                        if cells.len() == count {
                            break 'search;
                        }
                        queue.push_back(next);
                    }
                }
            }
            if cells.len() != count {
                return Err(format!(
                    "Click {count} connected, level squares or use a stack tile for the triggers."
                ));
            }
            staging = Some(Staging::new(cells, level));
        }
        let spare = if let Some(code) = options.spare() {
            let (w, h) = placement::stack_size(code).ok_or("Unknown stack tile size.")?;
            let fits =
                |t: Tile| (t.x..t.x + w).all(|x| (t.y..t.y + h).all(|y| free(Tile { x, y })));
            // Keep the entire footprint off the trigger stack while the helper is idle.
            let mut anchors = Vec::new();
            if triggers == 0 {
                anchors.push(start);
            } else {
                for dy in 0..h {
                    anchors.push((start.x + 1, start.y - dy).into());
                    anchors.push((start.x - w, start.y - dy).into());
                }
                for dx in 0..w {
                    anchors.push((start.x - dx, start.y + 1).into());
                    anchors.push((start.x - dx, start.y - h).into());
                }
            }
            Some(anchors.into_iter().find(|&at| fits(at)).ok_or_else(|| {
                format!(
                    "Select where to drop the {} stack tile{}.",
                    options.stack_label(),
                    if triggers > 0 {
                        " next to the triggers"
                    } else {
                        ""
                    }
                )
            })?)
        } else {
            None
        };
        Ok(Self { staging, spare })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RoomPresets;
    use plugins::testing::Client;

    #[test]
    fn auto_spare_avoids_overhangs_doors_snapshot_and_uneven_tiles() {
        let mut c = Client::with(RoomPresets::default());
        c.change_room(|r| {
            r.width = 8;
            r.length = 2;
        });
        let room = Room.info().unwrap();
        let mut rug = Furni {
            tile: Some((1, 1).into()),
            ..Default::default()
        };
        rug.class.width = 2;
        rug.class.length = 1;
        c.when(|| Furniture.all(), vec![rug]);
        c.when(|| Room.floor_height((3, 0)), Some(2.0));
        c.when(|| Room.height((3, 0)), Some(2.0));
        let spot = Space::spare(&room, (0, 0).into(), "tile_stackmagic2", |t| {
            t == (4, 1).into()
        });
        assert_eq!(spot, Some((5, 0).into()));
        assert!(Space::spare(&room, (0, 0).into(), "tile_stackmagic2", |t| t.x >= 4).is_none());
    }

    #[test]
    fn natural_staging_uses_only_connected_empty_squares_on_the_chosen_level() {
        let mut c = Client::with(RoomPresets::default());
        let room = Room.info().unwrap();
        let start = Tile::from((1, 1));
        let options = Options::default();
        for tile in [(2, 1), (0, 1)] {
            c.when(|| Room.floor_height(tile), Some(1.0));
            c.when(|| Room.height(tile), Some(1.0));
        }
        c.when(|| Room.height((1, 0)), Some(80.0));
        let area = Space::find(&room, start, 2, options, |_| false).unwrap();
        let stage = area.staging.unwrap();
        assert_eq!(stage.height, 0.0);
        assert_eq!(stage.tiles, [start, (1, 2).into()]);
        // The only level exit is now reserved for the layout.
        assert!(Space::find(&room, start, 2, options, |t| t == (1, 2).into()).is_err());
    }

    #[test]
    fn spare_search_checks_the_entire_footprint_and_the_room_boundaries() {
        let _c = Client::with(RoomPresets::default());
        let mut room = Room.info().unwrap();
        room.width = 9;
        room.length = 8;
        let options = Options::from_settings("Inventory only", "Drop a spare", "8 × 8");
        let start = Tile::from((8, 7));
        let area = Space::find(&room, start, 85, options, |_| false).unwrap();
        assert_eq!(area.staging.unwrap().tiles, [start]);
        assert_eq!(area.spare, Some((0, 0).into()));
        assert!(Space::find(&room, start, 85, options, |t| t == (0, 0).into()).is_err());
    }
}
