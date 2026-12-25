//! A single click reserves a level area for triggers and a spare Magic Tile.
use crate::{area::Area, placement, staging::Staging, supply::Options};
use plugins::prelude::*;
use std::collections::{BTreeSet, VecDeque};

pub(crate) struct Space {
    pub staging: Option<Staging>,
    pub spare: Option<Tile>,
}

impl Space {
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
            .ok_or("Choose an empty area on the floor.")?;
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
                "Choose an empty area outside the layout, snapshots and existing furniture.".into(),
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
                    "Choose an empty area with {count} connected level squares or use a Magic Tile to stack the triggers together."
                ));
            }
            staging = Some(Staging::new(cells, level));
        }
        let spare = if let Some(code) = options.spare() {
            let (w, h) = placement::stack_size(code).ok_or("Unknown Magic Tile size.")?;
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
                    "Choose an empty area with room for a {} Magic Tile{}.",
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
