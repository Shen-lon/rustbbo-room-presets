//! A snapshot WIRED records the poses of selected furniture at save time.
//! Stage only confirmed objects placed by this import and keep their original
//! poses until the matching save has finished (or the import is cancelled).
use crate::{
    placement::{self, Helper},
    preset::{Kind, Place},
};
use plugins::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
struct Target {
    tile: Tile,
    direction: Direction,
    height: Option<f32>,
    state: Option<i32>,
    tolerance: f32,
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.0051
}

impl Target {
    fn at(&self, f: &Furni) -> bool {
        f.tile == Some(self.tile)
            && f.direction == self.direction
            && self
                .height
                .is_none_or(|z| (z - f.height).abs() <= self.tolerance)
    }

    fn matches(&self, f: &Furni) -> bool {
        self.at(f) && self.state.is_none_or(|value| value == f.state)
    }
}

struct Entry {
    id: FurniId,
    class: String,
    original: Target,
    staged: Target,
    touched: bool,
}

fn integer(v: &Value, key: &str) -> Result<i32, String> {
    v[key]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| format!("Invalid snapshot {key}."))
}

impl Entry {
    fn new(f: Furni, b: &Value, origin: Tile, base: f32) -> Result<Self, String> {
        let tile = f.tile.ok_or("Snapshot target is not floor furniture.")?;
        let original = Target {
            tile,
            direction: f.direction,
            height: Some(f.height),
            state: Some(f.state),
            tolerance: 0.0051,
        };
        let tile = if let Some(location) = b.get("location") {
            let x = origin
                .x
                .checked_add(integer(location, "x")?)
                .ok_or("Invalid snapshot X offset.")?;
            let y = origin
                .y
                .checked_add(integer(location, "y")?)
                .ok_or("Invalid snapshot Y offset.")?;
            Tile { x, y }
        } else {
            tile
        };
        let direction = if b.get("rotation").is_some() {
            *Direction::ALL
                .get(integer(b, "rotation")? as usize)
                .ok_or("Invalid snapshot rotation.")?
        } else {
            f.direction
        };
        let height = if b.get("altitude").is_some() {
            let target = base + (integer(b, "altitude")? as f32) / 100.0;
            if !target.is_finite() || target < 0.0 {
                return Err(format!("Invalid snapshot height on room ID {}.", f.id));
            }
            Some(target)
        } else {
            None
        };
        let state = if let Some(value) = b.get("state") {
            Some(
                value
                    .as_str()
                    .and_then(|s| s.parse::<i32>().ok())
                    .ok_or("Invalid snapshot state.")?,
            )
        } else {
            None
        };
        Ok(Self {
            id: f.id,
            class: f.class.code,
            original,
            staged: Target {
                tile,
                direction,
                height,
                state,
                tolerance: 0.0051,
            },
            touched: false,
        })
    }

    fn current(&self) -> Result<Furni, String> {
        Furniture
            .with_id(self.id)
            .filter(|f| f.id == self.id && f.class.code == self.class)
            .ok_or_else(|| format!("{} (room ID {}) is missing.", self.class, self.id))
    }
}

enum Wait {
    Move,
    State(i32),
}

pub(crate) struct Pose {
    entries: Vec<Entry>,
    index: usize,
    restoring: bool,
    helper: Option<Helper>,
    helper_active: bool,
    preparing: Option<f32>,
    release: bool,
    pending: Option<(Wait, Duration)>,
    seen: Vec<i32>,
    // Let an outstanding move/state settle before running a cancelled
    // snapshot backwards. Otherwise a late response can undo the restoration.
    settle: Option<Duration>,
}

impl Pose {
    pub fn new(
        bindings: &[Value],
        live: &BTreeMap<i32, i32>,
        origin: Tile,
        base: f32,
        helper: Option<&Furni>,
    ) -> Result<Self, String> {
        let mut entries = Vec::with_capacity(bindings.len());
        let mut seen = BTreeSet::new();
        for b in bindings {
            let key = integer(b, "furniId")?;
            let id = *live
                .get(&key)
                .ok_or_else(|| format!("Missing snapshot target {key}."))?;
            if !seen.insert(id) || helper.is_some_and(|h| h.id.number == id) {
                return Err(format!("Invalid or repeated snapshot target {id}."));
            }
            let f = Furniture
                .with_id(id.into())
                .filter(|f| f.id.number == id && !f.id.on_wall)
                .ok_or_else(|| format!("Snapshot target {key} (room ID {id}) is missing."))?;
            let entry = Entry::new(f, b, origin, base)?;
            if entry.original.tile != entry.staged.tile
                && Room.floor_height(entry.staged.tile).is_none()
            {
                return Err(format!(
                    "The saved position for room ID {id} is outside this floor plan."
                ));
            }
            entries.push(entry);
        }
        entries.sort_by(|a, b| {
            a.staged
                .height
                .unwrap_or_default()
                .total_cmp(&b.staged.height.unwrap_or_default())
        });
        Self::from_entries(entries, helper, false)
    }

    // A one-way move uses the same helper and room acknowledgements as a
    // snapshot, but cancellation never sends an already released trigger back.
    pub fn release(
        item: &Place,
        id: i32,
        parking: Tile,
        parking_height: f32,
        origin: Tile,
        base: f32,
        helper: Option<&Furni>,
    ) -> Result<Self, String> {
        let f = Furniture
            .with_id(id.into())
            .filter(|f| {
                f.id == FurniId::from(id)
                    && f.tile == Some(parking)
                    && placement::at_height(f.height, parking_height)
                    && f.direction == Direction::ALL[item.rotation as usize]
                    && f.class.code == item.class_name
                    && Kind::from_code(&f.class.code) == Some(Kind::Trigger)
            })
            .ok_or_else(|| {
                format!("Check trigger {id} in the staging area at Z {parking_height:.2}.")
            })?;
        let mut entry = Entry::new(f, &Value::Null, origin, base)?;
        entry.staged = Target {
            tile: (origin.x + item.location.x, origin.y + item.location.y).into(),
            direction: Direction::ALL[item.rotation as usize],
            height: Some(base + item.location.z),
            state: None,
            tolerance: 0.0101,
        };
        let mut pose = Self::from_entries(vec![entry], helper, true)?;
        pose.exclude(Some(parking));
        Ok(pose)
    }

    fn from_entries(
        entries: Vec<Entry>,
        helper: Option<&Furni>,
        release: bool,
    ) -> Result<Self, String> {
        let helper = if entries.is_empty() {
            None
        } else {
            helper.map(Helper::new).transpose()?
        };
        Ok(Self {
            entries,
            index: 0,
            restoring: false,
            helper,
            helper_active: false,
            preparing: None,
            release,
            pending: None,
            seen: Vec::new(),
            settle: None,
        })
    }

    pub fn exclude(&mut self, tile: Option<Tile>) {
        if let Some(h) = &mut self.helper {
            h.exclude(tile);
        }
    }

    pub fn restore(&mut self) {
        if self.restoring {
            return;
        }
        self.restoring = true;
        self.preparing = None;
        self.entries.retain(|entry| entry.touched);
        self.entries.sort_by(|a, b| {
            a.original
                .height
                .unwrap_or_default()
                .total_cmp(&b.original.height.unwrap_or_default())
        });
        self.index = 0;
        self.seen.clear();
        self.settle = self.pending.take().map(|(_, deadline)| deadline);
    }

    pub fn step(&mut self, now: Duration) -> Result<bool, String> {
        self.advance(now, false)
    }

    // Only consecutive one-way trigger releases may share the tile.
    // A snapshot must always restore it before sending its WIRED save.
    pub fn release_step(
        &mut self,
        now: Duration,
        working: &mut Option<Helper>,
        more: bool,
    ) -> Result<bool, String> {
        debug_assert!(self.release);
        if let Some(mut helper) = working.take() {
            helper.exclude(Some(self.entries[0].original.tile));
            self.helper = Some(helper);
            self.helper_active = true;
        }
        if !self.advance(now, more)? {
            return Ok(false);
        }
        if more && self.helper_active {
            *working = self.helper.take();
            self.helper_active = false;
        }
        Ok(true)
    }

    fn advance(&mut self, now: Duration, keep_tile: bool) -> Result<bool, String> {
        if self.settle.is_some_and(|t| now < t) {
            return Ok(false);
        }
        self.settle = None;
        while let Some(entry) = self.entries.get_mut(self.index) {
            let target = if self.restoring {
                entry.original
            } else {
                entry.staged
            };
            let f = entry.current()?;
            if let Some((action, deadline)) = &self.pending {
                let ready = match action {
                    Wait::Move => target.at(&f),
                    Wait::State(before) => f.state != *before,
                };
                if !ready && now < *deadline {
                    return Ok(false);
                }
                self.pending = None;
                if !ready {
                    return Err(format!(
                        "Adjust {} (room ID {}) to tile ({}, {}), rotation {}, height {} and state {} before retrying.",
                        f.class.code,
                        f.id,
                        target.tile.x,
                        target.tile.y,
                        target.direction as u8,
                        target
                            .height
                            .map_or_else(|| "automatic".into(), |z| format!("{z:.2}")),
                        target
                            .state
                            .map_or_else(|| "unchanged".into(), |s| s.to_string())
                    ));
                }
            }
            if !target.at(&f) {
                let same_tile = f.tile == Some(target.tile);
                let size = placement::dimensions(&f.class, target.direction);
                if self.release && !entry.original.at(&f) {
                    return Err(format!(
                        "Check trigger {} at ({}, {}). Correct its position, height and rotation before retrying.",
                        f.id, target.tile.x, target.tile.y
                    ));
                }
                if self.preparing.is_none() {
                    let top = if same_tile {
                        f.height
                    } else if self.helper.is_some() || self.release {
                        Room.height(target.tile)
                            .ok_or("Cannot check destination height.")?
                    } else {
                        target.height.unwrap_or_default()
                    };
                    let z = target.height.unwrap_or(top);
                    if self.helper.is_some() {
                        if !close(top, z)
                            || (!same_tile && placement::needs_helper(target.tile, z, top, size))
                        {
                            self.preparing = Some(z);
                        }
                    } else if (same_tile || self.release) && (z - top).abs() > target.tolerance {
                        return Err(format!(
                            "Room ID {} needs height {z:.2}. Adjust the stack or use a stack tile.",
                            f.id
                        ));
                    }
                }
                // A height-map update can precede the helper's actual move.
                // Stay in prepare until both position and height are confirmed.
                if let Some(z) = self.preparing
                    && let Some(h) = self.helper.as_mut()
                {
                    self.helper_active = true;
                    if !h.prepare_for(now, target.tile, z, size)? {
                        return Ok(false);
                    }
                    self.preparing = None;
                }
                Furniture.move_to(f.id, target.tile, target.direction);
                entry.touched = true;
                self.pending = Some((Wait::Move, now + TIMEOUT));
                return Ok(false);
            }
            if !target.matches(&f) {
                if Kind::from_code(&entry.class).is_some()
                    || f.state < 0
                    || self.seen.len() >= 32
                    || self.seen.contains(&f.state)
                {
                    return Err(format!(
                        "Set room ID {} to snapshot state {} manually.",
                        f.id,
                        target.state.unwrap_or_default()
                    ));
                }
                self.seen.push(f.state);
                Furniture.use_it(f.id);
                entry.touched = true;
                self.pending = Some((Wait::State(f.state), now + TIMEOUT));
                return Ok(false);
            }
            self.index += 1;
            self.seen.clear();
        }
        if !keep_tile
            && self.helper_active
            && let Some(h) = self.helper.as_mut()
        {
            if !h.restore(now)? {
                return Ok(false);
            }
            self.helper_active = false;
        }
        // A move can shift other objects in a stack. Recheck all bindings so a
        // later move never silently invalidates an earlier one.
        for e in &self.entries {
            let target = if self.restoring { e.original } else { e.staged };
            if !target.matches(&e.current()?) {
                return Err(format!(
                    "Room ID {} shifted during positioning. Check the stack.",
                    e.id
                ));
            }
        }
        Ok(true)
    }

    /// Immediate best effort only. Normal cancellation uses restore + step.
    /// Call only while still in the same room and with building permission.
    pub fn cancel(&mut self) {
        if self.helper_active
            && let Some(h) = self.helper.as_mut()
        {
            h.cancel()
        }
        if self.release {
            return;
        }
        for e in self.entries.iter().filter(|e| e.touched) {
            if let Ok(f) = e.current()
                && !e.original.at(&f)
            {
                Furniture.move_to(e.id, e.original.tile, e.original.direction);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn item() -> Furni {
        Furni {
            id: 78.into(),
            tile: Some((3, 4).into()),
            height: 2.5,
            direction: Direction::South,
            state: 4,
            ..Default::default()
        }
    }
    #[test]
    fn offsets_can_be_negative_and_altitudes_are_hundredths() {
        let b = json!({"location":{"x":-2,"y":1},"altitude":105,"rotation":2,"state":"0"});
        let e = Entry::new(item(), &b, (8, 9).into(), 2.0).unwrap();
        assert_eq!(e.staged.tile, Tile { x: 6, y: 10 });
        assert_eq!(e.staged.direction, Direction::East);
        assert_eq!(e.staged.state, Some(0));
        assert!(close(e.staged.height.unwrap(), 3.05));
        assert!(e.original.matches(&item()));
    }
    #[test]
    fn missing_fields_do_not_request_state_or_height_changes() {
        let e = Entry::new(item(), &json!({}), (2, 2).into(), 9.0).unwrap();
        assert!(e.staged.matches(&item()));
        assert_eq!(e.staged.height, None);
        assert_eq!(e.staged.state, None);
    }
    #[test]
    fn invalid_snapshot_is_rejected_before_moving_any_items() {
        for b in [
            json!({"state":"wrong"}),
            json!({"rotation":8}),
            json!({"location":{"x":i32::MAX,"y":0}}),
            json!({"altitude":-1}),
        ] {
            assert!(Entry::new(item(), &b, (6, 6).into(), 0.0).is_err());
        }
        assert!(
            Pose::new(
                &[json!({"furniId":1})],
                &BTreeMap::new(),
                (0, 0).into(),
                0.0,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn waits_for_live_position_both_before_save_and_after_ack() {
        let mut c = plugins::testing::Client::with(crate::RoomPresets::default());
        let original = item();
        let id = original.id;
        let mut moved = original.clone();
        let goal = Tile { x: 5, y: 6 };
        moved.tile = Some(goal);
        moved.direction = Direction::East;
        let read = || Furniture.with_id(id);
        c.when(read, Some(original.clone()));
        let binding = json!({"furniId":9,"location":{"x":2,"y":1},"rotation":2});
        let mut pose = Pose::new(
            &[binding],
            &BTreeMap::from([(9, 78)]),
            (3, 5).into(),
            0.0,
            None,
        )
        .unwrap();
        assert!(!pose.step(Duration::ZERO).unwrap());
        assert!(c.did(|| Furniture.move_to(id, goal, Direction::East)));
        assert!(!pose.step(Duration::from_secs(1)).unwrap());
        c.when(read, Some(moved));
        assert!(pose.step(Duration::from_secs(2)).unwrap());
        pose.restore();
        assert!(!pose.step(Duration::from_secs(3)).unwrap());
        assert!(c.did(|| Furniture.move_to(id, original.tile.unwrap(), original.direction)));
        c.when(read, Some(original));
        assert!(pose.step(Duration::from_secs(4)).unwrap());
    }

    #[test]
    fn a_late_move_during_cancellation_is_restored_too() {
        let mut c = plugins::testing::Client::with(crate::RoomPresets::default());
        let before = item();
        let id = before.id;
        let read = || Furniture.with_id(id);
        c.when(read, Some(before.clone()));
        let binding = json!({"furniId":9,"rotation":2});
        let mut pose = Pose::new(
            &[binding],
            &BTreeMap::from([(9, 78)]),
            (3, 5).into(),
            0.0,
            None,
        )
        .unwrap();
        assert!(!pose.step(Duration::ZERO).unwrap());
        pose.restore();
        assert!(!pose.step(Duration::from_secs(1)).unwrap());
        let changed = Furni {
            direction: Direction::East,
            ..before.clone()
        };
        c.when(read, Some(changed));
        assert!(!pose.step(Duration::from_secs(5)).unwrap());
        assert!(c.did(|| Furniture.move_to(id, before.tile.unwrap(), before.direction)));
        c.when(read, Some(before));
        assert!(pose.step(Duration::from_secs(6)).unwrap());
    }
}
