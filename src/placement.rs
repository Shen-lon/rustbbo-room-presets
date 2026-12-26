//! One inventory placement at a time. Inventory IDs are not necessarily the
//! IDs assigned in the room. Never infer one from the sign of the other.
use crate::{
    club::Offer,
    preset::{Kind, Place},
};
use plugins::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const WAIT: Duration = Duration::from_secs(8);
const MAX_STACK: f32 = 80.0;
const HEIGHT_TOLERANCE: f32 = 0.0101;

fn player() -> Result<i32, String> {
    Me.about()
        .map(|m| m.id)
        .filter(|id| *id > 0)
        .ok_or_else(|| "Your account ID is unavailable.".to_string())
}

pub(crate) fn at_height(actual: f32, wanted: f32) -> bool {
    (actual - wanted).abs() <= HEIGHT_TOLERANCE
}

// Rustbbo session/ownership.rs separates club pieces from both inventory
// objects and temporary WIRED-generated items by the live ID range.
fn club_id(id: i32) -> bool {
    id >= i32::MAX - 65_535
}

/// North-facing dimensions in room coordinates. The rectangular tile's
/// long side runs along X when facing North, as in G-Presets StackTileUtils.
pub(crate) fn stack_size(code: &str) -> Option<(i32, i32)> {
    match code {
        "tile_stackmagic" => Some((1, 1)),
        "tile_stackmagic1" => Some((2, 1)),
        "tile_stackmagic2" => Some((2, 2)),
        "tile_stackmagic4x4" => Some((4, 4)),
        "tile_stackmagic6x6" => Some((6, 6)),
        "tile_stackmagic8x8" => Some((8, 8)),
        _ => None,
    }
}

pub(crate) fn is_helper(f: &Furni) -> bool {
    !f.id.on_wall && f.tile.is_some() && stack_size(&f.class.code).is_some()
}

// Furniture.near(tile, 0) reports only anchors. A rug whose anchor is
// several tiles away can still block this tile. Use the same orientation
// convention as Rustbbo's game_furni::moving::oriented.
pub(crate) fn dimensions(class: &FurniClass, direction: Direction) -> (i32, i32) {
    let mut w = i32::from(class.width.max(1));
    let mut l = i32::from(class.length.max(1));
    if matches!(direction as u8 % 4, 1 | 2) {
        std::mem::swap(&mut w, &mut l);
    }
    (w, l)
}

fn overlaps(f: &Furni, tile: Tile, size: (i32, i32)) -> bool {
    let Some(at) = f.tile.filter(|_| !f.id.on_wall) else {
        return false;
    };
    let (w, l) = dimensions(&f.class, f.direction);
    at.x < tile.x.saturating_add(size.0)
        && tile.x < at.x.saturating_add(w)
        && at.y < tile.y.saturating_add(size.1)
        && tile.y < at.y.saturating_add(l)
}

pub(crate) fn occupies(f: &Furni, tile: Tile) -> bool {
    overlaps(f, tile, (1, 1))
}

/// Room.height masks the stack's blocked bit. Even a matching height,
/// including zero, can be on top of furniture that needs a stack tile.
pub(crate) fn needs_helper(tile: Tile, z: f32, top: f32, size: (i32, i32)) -> bool {
    !at_height(top, z)
        || Room
            .floor_height(tile)
            .is_some_and(|floor| top > floor + 0.0051)
        || !Furniture.near(tile, 0).is_empty()
        || Furniture.all().iter().any(|f| overlaps(f, tile, size))
}

#[derive(Clone, Copy, Debug)]
struct Cover {
    target: Tile,
    anchor: Tile,
    direction: Direction,
}

impl Cover {
    fn fits(self, size: (i32, i32), item: (i32, i32)) -> bool {
        let (w, h) = if matches!(self.direction, Direction::East | Direction::West) {
            (size.1, size.0)
        } else {
            size
        };
        self.anchor.x + w >= self.target.x + item.0 && self.anchor.y + h >= self.target.y + item.1
    }
}

// Find an in-bounds, level footprint containing the desired tile. Never
// move floor furniture to clear space. At most (2 * side - 1)^2 tile reads.
fn covering(
    target: Tile,
    size: (i32, i32),
    direction: Direction,
    floor: impl FnMut(Tile) -> Option<f32>,
) -> Option<Cover> {
    preferred_cover(target, size, direction, (1, 1), floor, |_| true)
}

pub(crate) fn can_cover(
    target: Tile,
    helper: &Furni,
    item: (i32, i32),
    floor: impl FnMut(Tile) -> Option<f32>,
) -> bool {
    let Some(size) = stack_size(&helper.class.code) else {
        return false;
    };
    let Some(c) = preferred_cover(target, size, helper.direction, item, floor, |_| true) else {
        return false;
    };
    c.fits(size, item)
}

fn preferred_cover(
    target: Tile,
    size: (i32, i32),
    direction: Direction,
    item: (i32, i32),
    mut floor: impl FnMut(Tile) -> Option<f32>,
    clear: impl Fn(Tile) -> bool,
) -> Option<Cover> {
    let z = floor(target)?;
    let mut heights = BTreeMap::new();
    heights.insert((target.x, target.y), Some(z));
    let try_sizes = if size.0 == size.1 {
        vec![(size.0, size.1, direction)]
    } else {
        vec![
            (size.0, size.1, Direction::North),
            (size.1, size.0, Direction::East),
        ]
    };
    let mut candidates = Vec::new();
    for (w, l, orientation) in try_sizes {
        for dx in 0..w {
            for dy in 0..l {
                let anchor = Tile {
                    x: target.x - dx,
                    y: target.y - dy,
                };
                if anchor.x >= 0 && anchor.y >= 0 {
                    let partial = w - dx < item.0 || l - dy < item.1;
                    candidates.push(((partial, dx * dx + dy * dy), anchor, w, l, orientation));
                }
            }
        }
    }
    // Try nearby anchors first, considering both rotations before falling
    // back to an occupied anchor. Only the anchor needs to be clear.
    candidates.sort_by_key(|c| c.0);
    let mut fallback = None;
    for ((partial, _), anchor, w, l, direction) in candidates {
        // A partial tile cannot level the far end of a sofa. Prefer a
        // complete fit even when that means using an occupied anchor.
        if partial && fallback.is_some_and(|c: Cover| c.fits(size, item)) {
            return fallback;
        }
        if (anchor.x..anchor.x + w).all(|x| {
            (anchor.y..anchor.y + l).all(|y| {
                *heights
                    .entry((x, y))
                    .or_insert_with(|| floor(Tile { x, y }))
                    == Some(z)
            })
        }) {
            let c = Cover {
                target,
                anchor,
                direction,
            };
            if clear(anchor) {
                return Some(c);
            }
            fallback.get_or_insert(c);
        }
    }
    fallback
}

#[derive(Debug, Clone, Copy)]
enum Adjustment {
    Move {
        from: Tile,
        to: Tile,
        direction: Direction,
        retried: bool,
    },
    Lift(f32),
}

/// Only a tile explicitly selected by the user can be moved by this helper.
/// A pending move and height request each require a matching room update.
#[derive(Debug)]
pub(crate) struct Helper {
    room: i32,
    owner: i32,
    id: FurniId,
    home: Tile,
    height: f32,
    direction: Direction,
    size: (i32, i32),
    cover: Option<Cover>,
    excluded: Option<Tile>,
    away: bool,
    pending: Option<(Adjustment, Duration)>,
}

impl Helper {
    pub fn new(f: &Furni) -> Result<Self, String> {
        let owner = player()?;
        let room = Room.info().ok_or("Leave the tile in the room.")?;
        if !is_helper(f) || !(f.owner_id == owner || (club_id(f.id.number) && room.is_mine())) {
            return Err("Select one of your stack tiles or a club tile in your own room.".into());
        }
        if !(0.0..=MAX_STACK).contains(&f.height) {
            return Err("The selected tile's height cannot be restored.".into());
        }
        Ok(Self {
            room: room.id,
            owner,
            id: f.id,
            home: f.tile.ok_or("Place the stack tile on the floor.")?,
            size: stack_size(&f.class.code).ok_or("Unknown stack tile size.")?,
            cover: None,
            excluded: None,
            height: f.height,
            direction: f.direction,
            away: false,
            pending: None,
        })
    }

    /// Keep every square of the helper clear of the trigger parking tile.
    pub fn exclude(&mut self, tile: Option<Tile>) {
        if self.excluded != tile {
            self.excluded = tile;
            self.cover = None;
        }
    }

    fn current(&self) -> Result<Furni, String> {
        if Room
            .info()
            .is_none_or(|r| r.id != self.room || !r.can_build())
            || player()? != self.owner
        {
            return Err("The stack tile's room or building rights changed.".into());
        }
        Furniture
            .with_id(self.id)
            .filter(|f| {
                f.id == self.id
                    && is_helper(f)
                    && stack_size(&f.class.code) == Some(self.size)
                    && (f.owner_id == self.owner || club_id(f.id.number))
            })
            .ok_or_else(|| format!("Cannot find your stack tile (room ID {}).", self.id.number))
    }

    fn position(
        &mut self,
        now: Duration,
        tile: Tile,
        direction: Direction,
        height: f32,
    ) -> Result<bool, String> {
        let f = self.current()?;
        if !self.away
            && (f.tile != Some(self.home)
                || !at_height(f.height, self.height)
                || self.direction != f.direction)
        {
            return Err("The stack tile moved after selection. Select it again.".into());
        }
        // A cancelled snapshot can ask for restoration while the previous
        // movement is still in flight. Its starting location is not an ACK.
        if let Some((request, sent)) = self.pending {
            let arrived = match request {
                Adjustment::Move { to, direction, .. } => {
                    f.tile == Some(to) && f.direction == direction
                }
                Adjustment::Lift(z) => (f.height - z).abs() <= 0.0051,
            };
            let elapsed = now.saturating_sub(sent);
            if !arrived && elapsed < WAIT {
                // The SDK silently ignores move_to before the helper model
                // loads. Retry that same move once if it has not started.
                // Never repeat a placement or a move superseded by restore.
                if elapsed >= Duration::from_secs(2)
                    && let Adjustment::Move {
                        from,
                        to,
                        direction: d,
                        retried: false,
                    } = request
                    && (to, d) == (tile, direction)
                    && f.tile == Some(from)
                {
                    Furniture.move_to(self.id, to, d);
                    self.pending = Some((
                        Adjustment::Move {
                            from,
                            to,
                            direction: d,
                            retried: true,
                        },
                        sent,
                    ));
                }
                return Ok(false);
            }
            self.pending = None;
            if !arrived {
                return Err(match request {
                    Adjustment::Move { to, .. } => format!(
                        "stack tile {} did not move to ({}, {}).",
                        self.id.number, to.x, to.y
                    ),
                    Adjustment::Lift(z) => {
                        format!("stack tile {} did not reach height {z:.2}.", self.id.number)
                    }
                });
            }
        }
        if f.tile != Some(tile) || f.direction != direction {
            let from = f.tile.ok_or("The stack tile has left the floor.")?;
            Furniture.move_to(self.id, tile, direction);
            self.away = true;
            self.pending = Some((
                Adjustment::Move {
                    from,
                    to: tile,
                    direction,
                    retried: false,
                },
                now,
            ));
            return Ok(false);
        }
        if (f.height - height).abs() > 0.0051 {
            Outgoing::SetCustomStackingHeight
                .send((self.id.number, (height * 100.0).round() as i32));
            self.away = true;
            self.pending = Some((Adjustment::Lift(height), now));
            return Ok(false);
        }
        Ok(true)
    }

    pub fn prepare_for(
        &mut self,
        now: Duration,
        tile: Tile,
        height: f32,
        item: (i32, i32),
    ) -> Result<bool, String> {
        let (w, l) = if matches!(self.direction, Direction::East | Direction::West) {
            (self.size.1, self.size.0)
        } else {
            self.size
        };
        if (self.home.x..self.home.x + w).contains(&tile.x)
            && (self.home.y..self.home.y + l).contains(&tile.y)
        {
            return Err("The stack tile overlaps the layout. Choose a spot outside it.".into());
        }
        if !(0.0..=MAX_STACK).contains(&height) {
            return Err(format!(
                "Height {height:.2} is outside the stack tile range."
            ));
        }
        let spot = if let Some(c) = self
            .cover
            .filter(|c| c.target == tile && c.fits(self.size, item))
        {
            c
        } else {
            let floor = |t| {
                if Some(t) == self.excluded {
                    None
                } else {
                    Room.floor_height(t)
                }
            };
            let c = if self.size == (1, 1) {
                covering(tile, self.size, self.direction, floor)
            } else {
                let items = Furniture.all();
                preferred_cover(tile, self.size, self.direction, item, floor, |at| {
                    !items.iter().any(|f| f.id != self.id && occupies(f, at))
                })
            }
            .ok_or_else(|| {
                let reason = if self.excluded.is_some() {
                    " while keeping trigger parking clear"
                } else {
                    ""
                };
                format!(
                    "No level {} × {} stack tile footprint covers ({}, {}){reason}.",
                    self.size.0, self.size.1, tile.x, tile.y
                )
            })?;
            self.cover = Some(c);
            c
        };
        self.position(now, spot.anchor, spot.direction, height)
    }

    pub fn restore(&mut self, now: Duration) -> Result<bool, String> {
        if self.away {
            if !self.position(now, self.home, self.direction, self.height)? {
                return Ok(false);
            }
            self.away = false;
        }
        self.cover = None;
        Ok(true)
    }

    /// Cancellation can end the timer or the room immediately. Issue a
    /// best-effort return, including when a move may still be in flight.
    pub fn cancel(&mut self) {
        if self.away && self.current().is_ok() {
            Furniture.move_to(self.id, self.home, self.direction);
            Outgoing::SetCustomStackingHeight
                .send((self.id.number, (self.height * 100.0).round() as i32));
            self.pending = None;
            self.away = false;
            self.cover = None;
        }
    }
}

#[derive(Debug)]
enum Source {
    Inventory(i32),
    Club(Offer),
}

#[derive(Debug)]
pub(crate) struct Placement {
    source: Source,
    owner: i32,
    class: String,
    tile: Tile,
    direction: Direction,
    size: (i32, i32),
    z: f32,
    state: Option<i32>,
    helper: Option<Helper>,
    using_helper: bool,
    sent: bool,
    waiting: Option<Duration>,
    candidate: Option<i32>,
    ambiguous: bool,
    removed: bool,
    state_wait: Option<(i32, Duration)>,
    tried: BTreeSet<i32>,
}

impl Placement {
    pub fn new(
        item: &Place,
        owned: &OwnedFurni,
        origin: Tile,
        base: f32,
        helper: Option<&Furni>,
    ) -> Result<Self, String> {
        if owned.class.on_wall || owned.class.code != item.class_name {
            return Err(format!(
                "Inventory item {} does not match {}.",
                owned.id, item.class_name
            ));
        }
        Self::for_source(
            item,
            Source::Inventory(owned.id),
            origin,
            base,
            helper,
            Some(&owned.class),
        )
    }

    pub fn builder(
        item: &Place,
        offer: &Offer,
        origin: Tile,
        base: f32,
        helper: Option<&Furni>,
    ) -> Result<Self, String> {
        if offer.class != item.class_name
            || offer.offer_id < 0
            || offer.page_id < -1
            || offer.extra.len() > 4096
        {
            return Err(format!("Invalid club offer for {}.", item.class_name));
        }
        let class = helper.and_then(|_| Furniture.class_named(&item.class_name));
        Self::for_source(
            item,
            Source::Club(offer.clone()),
            origin,
            base,
            helper,
            class.as_ref(),
        )
    }

    fn for_source(
        item: &Place,
        source: Source,
        origin: Tile,
        base: f32,
        helper: Option<&Furni>,
        class: Option<&FurniClass>,
    ) -> Result<Self, String> {
        let z = base + item.location.z;
        if !z.is_finite() || z < 0.0 {
            return Err(format!("Invalid target height for {}.", item.class_name));
        }
        let x = origin
            .x
            .checked_add(item.location.x)
            .ok_or("Invalid target X.")?;
        let y = origin
            .y
            .checked_add(item.location.y)
            .ok_or("Invalid target Y.")?;
        if x < 0 || y < 0 {
            return Err("Negative tile position.".into());
        }
        let direction = Direction::ALL
            .get(item.rotation as usize)
            .copied()
            .ok_or("Unknown rotation.")?;
        let state = if Kind::from_code(&item.class_name).is_some() {
            None
        } else {
            item.state
                .as_deref()
                .map(|s| {
                    s.parse::<i32>()
                        .ok()
                        .filter(|n| *n >= 0)
                        .ok_or_else(|| format!("Invalid numeric state for {}.", item.class_name))
                })
                .transpose()?
        };
        let removed = matches!(source, Source::Club(_));
        Ok(Self {
            source,
            owner: player()?,
            class: item.class_name.clone(),
            tile: Tile { x, y },
            direction,
            size: class.map_or((1, 1), |c| dimensions(c, direction)),
            z,
            state,
            helper: helper.map(Helper::new).transpose()?,
            using_helper: false,
            sent: false,
            waiting: None,
            candidate: None,
            ambiguous: false,
            removed,
            state_wait: None,
            tried: BTreeSet::new(),
        })
    }

    pub fn exclude(&mut self, tile: Option<Tile>) {
        if let Some(helper) = &mut self.helper {
            helper.exclude(tile);
        }
    }

    pub fn sent(&self) -> bool {
        self.sent
    }

    // A best-effort return may still be in flight after an error.
    // Never start the next item while its helper is away from home.
    pub fn helper_ready(&self) -> bool {
        self.helper.as_ref().is_none_or(|h| {
            h.current().is_ok_and(|f| {
                f.tile == Some(h.home)
                    && f.direction == h.direction
                    && at_height(f.height, h.height)
            })
        })
    }

    pub fn destination(&self) -> (Tile, String) {
        (self.tile, self.class.clone())
    }

    fn matches(&self, f: &Furni) -> bool {
        let attributed = match &self.source {
            Source::Club(_) => club_id(f.id.number),
            Source::Inventory(_) => !club_id(f.id.number) && f.owner_id == self.owner,
        };
        !f.id.on_wall && attributed && f.class.code == self.class && f.tile == Some(self.tile)
    }

    pub fn added(&mut self, f: &Furni) {
        if !self.sent || !self.matches(f) || self.helper.as_ref().is_some_and(|h| h.id == f.id) {
            return;
        }
        if self.candidate.is_some_and(|id| id != f.id.number) {
            self.ambiguous = true
        } else {
            self.candidate = Some(f.id.number)
        }
    }

    pub fn gone(&mut self, f: &OwnedFurni) {
        if self.sent
            && matches!(self.source,Source::Inventory(id) if id==f.id)
            && !f.class.on_wall
            && f.class.code == self.class
        {
            self.removed = true
        }
    }

    pub fn live(&self) -> Option<i32> {
        self.candidate.filter(|_| self.removed && !self.ambiguous)
    }

    pub fn status(&self) -> String {
        let action = if !self.sent {
            "Placing"
        } else if self.live().is_none() {
            "Confirming"
        } else {
            "Checking"
        };
        let id = self.live().map_or_else(
            || match &self.source {
                Source::Inventory(id) => format!("inventory ID {id}"),
                Source::Club(offer) => format!("BC offer {}", offer.offer_id),
            },
            |i| format!("room ID {i}"),
        );
        format!(
            "{action} {} ({id}) at ({}, {}), Z {:.2}",
            self.class, self.tile.x, self.tile.y, self.z
        )
    }

    pub fn cancel(&mut self) {
        if let Some(h) = &mut self.helper {
            h.cancel()
        }
    }

    pub fn retry(&mut self) {
        // Never unset 'sent'. A late reply must not cause another drop.
        self.waiting = None;
        self.state_wait = None;
        self.tried.clear();
        if !self.sent {
            self.using_helper = false
        }
    }

    pub fn step(&mut self, now: Duration) -> Result<Option<i32>, String> {
        self.batch_step(now, false)
    }

    // Transfer the original home, height and verified position together. A
    // later item may have a different trigger exclusion or footprint.
    pub fn resume_helper(&mut self, mut helper: Helper) {
        helper.exclude(self.helper.as_ref().and_then(|h| h.excluded));
        self.helper = Some(helper);
    }

    pub fn take_helper(&mut self) -> Option<Helper> {
        self.helper.take().filter(|h| h.away)
    }

    pub fn batch_step(&mut self, now: Duration, keep_tile: bool) -> Result<Option<i32>, String> {
        let progress = self.advance(now, keep_tile);
        if progress.is_err() {
            self.cancel()
        }
        progress
    }

    fn advance(&mut self, now: Duration, keep_tile: bool) -> Result<Option<i32>, String> {
        if !self.sent {
            if !self.using_helper {
                let top = Room
                    .height(self.tile)
                    .ok_or_else(|| format!("No floor at ({}, {}).", self.tile.x, self.tile.y))?;
                self.using_helper =
                    self.helper.is_some() && needs_helper(self.tile, self.z, top, self.size);
                if self.helper.is_none() && !at_height(top, self.z) {
                    return Err(format!(
                        "{} needs height {:.2}, but the stack is {top:.2}. Adjust it before retrying or select a stack tile.",
                        self.class, self.z
                    ));
                }
            }
            if self.using_helper {
                let h = self.helper.as_mut().ok_or("A stack tile is required.")?;
                if !h.prepare_for(now, self.tile, self.z, self.size)? {
                    return Ok(None);
                }
            }
            // The SDK's Inventory.place_at always sends North. The native
            // PlaceObject format is needed for rotated multi-tile furniture.
            match &self.source {
                Source::Inventory(id) if self.direction == Direction::North => {
                    Inventory.place_at(*id, self.tile)
                }
                Source::Inventory(id) => Outgoing::PlaceObject.send(format!(
                    "{id} {} {} {}",
                    self.tile.x, self.tile.y, self.direction as i32
                )),
                // This flag must be false. Only the player can accept a native
                // Builders Club placement warning prompted by the hotel.
                Source::Club(offer) => Outgoing::BuildersClubPlaceRoomItem.send((
                    offer.page_id,
                    offer.offer_id,
                    &offer.extra,
                    self.tile.x,
                    self.tile.y,
                    self.direction as i32,
                    false,
                )),
            }
            self.sent = true;
            self.waiting = Some(now);
            return Ok(None);
        }
        if self.ambiguous {
            return Err(format!(
                "More than one matching {} arrived. Cannot safely identify the new furniture.",
                self.class
            ));
        }
        let started = *self.waiting.get_or_insert(now);
        // Rustbbo normally emits FurniGone for both single and batch removals.
        // A full inventory refresh can replace the list without that event.
        if let Source::Inventory(id) = self.source
            && self.candidate.is_some()
            && !self.removed
            && now.saturating_sub(started) >= WAIT
            && Inventory.is_loaded(Belongings::Furni)
        {
            self.removed = !Inventory.furni().iter().any(|i| i.id == id);
        }
        let Some(id) = self.live() else {
            let deadline = if matches!(self.source, Source::Club(_)) {
                Duration::from_secs(45)
            } else {
                WAIT
            };
            if now.saturating_sub(started) >= deadline {
                return Err(match self.source {
                    Source::Inventory(id) => format!(
                        "No confirmed placement of {} (inventory ID {id}). Retry checks for a late reply without dropping a second item.",
                        self.class
                    ),
                    Source::Club(_) => format!(
                        "No club placement confirmed for {}. Check the client for a Builders Club warning and retry to recheck.",
                        self.class
                    ),
                });
            }
            return Ok(None);
        };
        let Some(f) = Furniture
            .with_id(FurniId::from(id))
            .filter(|f| f.id.number == id && self.matches(f))
        else {
            if now.saturating_sub(started) >= WAIT {
                return Err(format!(
                    "{} (room ID {id}) is missing or moved from the chosen tile.",
                    self.class
                ));
            }
            return Ok(None);
        };
        if !keep_tile
            && let Some(h) = &mut self.helper
            && !h.restore(now)?
        {
            return Ok(None);
        }
        if !at_height(f.height, self.z) || f.direction != self.direction {
            return Err(format!(
                "{} (room ID {id}) landed at Z {:.2}, rotation {}. Correct it to Z {:.2}, rotation {} and retry.",
                self.class, f.height, f.direction as u8, self.z, self.direction as u8
            ));
        }
        if let Some(wanted) = self.state
            && f.state != wanted
        {
            if let Some((before, sent)) = self.state_wait
                && f.state == before
            {
                if now.saturating_sub(sent) >= WAIT {
                    return Err(format!(
                        "{} (room ID {id}) did not change. Set it to state {wanted} and retry.",
                        self.class
                    ));
                }
                return Ok(None);
            }
            if self.tried.len() >= 64 || !self.tried.insert(f.state) {
                return Err(format!(
                    "{} (room ID {id}) did not reach state {wanted}. Check the item and retry.",
                    self.class
                ));
            }
            self.state_wait = Some((f.state, now));
            Furniture.use_it(f.id);
            return Ok(None);
        }
        Ok(Some(id))
    }
}

fn integer(row: &Value, key: &str) -> Result<i32, String> {
    row[key]
        .as_str()
        .and_then(|v| v.parse().ok())
        .or_else(|| row[key].as_i64().and_then(|n| i32::try_from(n).ok()))
        .ok_or_else(|| format!("Invalid {key} value in furniture data."))
}

fn advertisement(row: &Value) -> Result<Vec<String>, String> {
    let url = row["imageUrl"]
        .as_str()
        .ok_or("Missing background image URL.")?;
    let url = url
        .strip_prefix("http://")
        .map_or_else(|| url.to_string(), |path| format!("https://{path}"));
    if !url.is_empty() {
        let host = url
            .strip_prefix("https://")
            .and_then(|s| s.split(['/', '?', '#']).next())
            .ok_or("Background images require an HTTPS URL.")?;
        if host.is_empty()
            || host.contains('@')
            || url.len() > 4096
            || url.contains('\\')
            || url.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("Invalid background image URL.".into());
        }
    }
    let mut fields = vec!["imageUrl".to_string(), url];
    for key in ["offsetX", "offsetY", "offsetZ"] {
        let n = if row.get(key).is_none() {
            0
        } else {
            integer(row, key)?
        };
        fields.extend([key.to_string(), n.to_string()]);
    }
    Ok(fields)
}

/// Never derive an operation, the target ID or a room-wide color scope
/// from auxiliary fields in the file. The target is the confirmed new item.
pub(crate) fn apply_extras(
    live: i32,
    class: &str,
    ad: Option<&Value>,
    color: Option<&Value>,
) -> Result<(), String> {
    if ad.is_none() && color.is_none() {
        return Ok(());
    }
    let actor = player()?;
    let f = Furniture
        .with_id(FurniId::from(live))
        .ok_or_else(|| format!("Missing room ID {live}."))?;
    if f.id.on_wall
        || f.id.number != live
        || !(f.owner_id == actor || (club_id(live) && Room.can_build()))
        || f.class.code != class
    {
        return Err(format!("Unexpected owner or type for room ID {live}."));
    }
    match (ad, color) {
        (Some(row), None) if class == "ads_background" => {
            let fields = advertisement(row)?;
            Outgoing::SetObjectData.send((live, fields));
        }
        (None, Some(row)) if class.contains("recolorable") => {
            let channel = |key| {
                integer(row, key).and_then(|v| {
                    if (0..=255).contains(&v) {
                        Ok(v)
                    } else {
                        Err(format!("Invalid {key} channel."))
                    }
                })
            };
            Outgoing::RecolorFurniture.send((
                live,
                0i32,
                channel("red")?,
                channel("green")?,
                channel("blue")?,
            ));
        }
        _ => return Err(format!("Unexpected background or color data for {class}.")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RoomPresets, preset::Location};
    use plugins::testing::Client;
    use serde_json::json;

    fn setup() -> (Client<RoomPresets>, Place, OwnedFurni, Furni) {
        let mut c = Client::with(RoomPresets::default());
        c.when(
            || Me.about(),
            Some(Myself {
                id: 5,
                ..Default::default()
            }),
        );
        c.when(
            || Room.info(),
            Some(RoomInfo {
                id: 4,
                rights: RoomRights::Owner,
                ..Default::default()
            }),
        );
        c.when(|| Room.height((4, 3)), Some(1.0));
        let item = Place {
            id: 1,
            name: String::new(),
            class_name: "lamp".into(),
            rotation: 0,
            location: Location { x: 1, y: 0, z: 0.0 },
            state: None,
        };
        let owned = OwnedFurni {
            id: -61,
            class: FurniClass {
                code: "lamp".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let f = Furni {
            id: 932.into(),
            owner_id: 5,
            class: owned.class.clone(),
            tile: Some((4, 3).into()),
            height: 1.0,
            ..Default::default()
        };
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        (c, item, owned, f)
    }

    #[test]
    fn requires_both_confirmations_ignores_wrong_owner_and_never_uses_strip_id_as_live_id() {
        let (c, item, owned, f) = setup();
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 1.0, None).unwrap();
        let now = Duration::ZERO;
        p.added(&f);
        assert_eq!(p.step(now), Ok(None));
        assert!(c.did(|| Inventory.place_at(-61, (4, 3))));
        p.gone(&owned);
        p.added(&Furni {
            owner_id: 2,
            ..f.clone()
        });
        assert_eq!(p.step(now), Ok(None));
        p.added(&f);
        assert_eq!(p.step(now), Ok(Some(932)));
    }

    #[test]
    fn retry_after_timeout_does_not_send_another_drop() {
        let (mut c, mut item, owned, mut f) = setup();
        item.rotation = 4;
        f.direction = Direction::South;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 1.0, None).unwrap();
        assert_eq!(p.step(Duration::ZERO), Ok(None));
        assert!(c.did(|| Outgoing::PlaceObject.send("-61 4 3 4")));
        assert!(p.step(WAIT).is_err());
        c.forget();
        p.retry();
        assert_eq!(p.step(WAIT), Ok(None));
        assert!(!c.did(|| Outgoing::PlaceObject.send("-61 4 3 4")));
        p.added(&f);
        p.gone(&owned);
        assert_eq!(p.step(WAIT), Ok(Some(932)));
    }

    #[test]
    fn no_state_click_until_confirmed_and_no_repeats_until_state_changes() {
        let (mut c, mut item, owned, mut f) = setup();
        item.state = Some("1".to_string());
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 1.0, None).unwrap();
        let t = Duration::ZERO;
        p.step(t).unwrap();
        p.added(&f);
        assert_eq!(p.step(t), Ok(None));
        assert!(!c.did(|| Furniture.use_it(f.id)));
        p.gone(&owned);
        assert_eq!(p.step(t), Ok(None));
        assert!(c.did(|| Furniture.use_it(f.id)));
        c.forget();
        assert_eq!(p.step(t), Ok(None));
        assert!(!c.did(|| Furniture.use_it(f.id)));
        f.state = 1;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        assert_eq!(p.step(t), Ok(Some(932)));
    }

    #[test]
    fn helper_checks_location_and_height_both_ways() {
        let (mut c, _, _, mut tile) = setup();
        tile.class = FurniClass {
            code: "tile_stackmagic".to_string(),
            width: 1,
            length: 1,
            ..Default::default()
        };
        let id = tile.id;
        c.when(|| Furniture.with_id(id), Some(tile.clone()));
        let mut h = Helper::new(&tile).unwrap();
        let dest = (6, 6).into();
        let t = Duration::ZERO;
        assert!(!h.prepare_for(t, dest, 2.1, (1, 1)).unwrap());
        assert!(c.did(|| Furniture.move_to(id, dest, Direction::North)));
        let mut moved = Furni {
            tile: Some(dest),
            ..tile.clone()
        };
        c.when(|| Furniture.with_id(id), Some(moved.clone()));
        assert!(!h.prepare_for(t, dest, 2.1, (1, 1)).unwrap());
        assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((932i32, 210i32))));
        moved.height = 2.1;
        c.when(|| Furniture.with_id(id), Some(moved));
        assert!(h.prepare_for(t, dest, 2.1, (1, 1)).unwrap());
        assert!(!h.restore(t).unwrap());
        assert!(c.did(|| Furniture.move_to(id, (4, 3), Direction::North)));
        c.when(
            || Furniture.with_id(id),
            Some(Furni {
                height: 2.1,
                ..tile.clone()
            }),
        );
        assert!(!h.restore(t).unwrap());
        assert!(c.did(|| Outgoing::SetCustomStackingHeight.send((932i32, 100i32))));
        c.when(|| Furniture.with_id(id), Some(tile));
        assert!(h.restore(t).unwrap());
    }

    #[test]
    fn zero_height_rug_under_target_uses_clear_anchor_in_the_other_rotation() {
        let (mut c, item, owned, mut rug) = setup();
        let target = Tile::from((4, 3));
        c.when(|| Room.height(target), Some(0.0));
        rug.tile = Some((3, 3).into());
        rug.height = 0.0;
        rug.class.code = "rug".into();
        rug.class.width = 1;
        rug.class.length = 2;
        rug.direction = Direction::East;
        c.when(|| Furniture.all(), vec![rug]);
        let mut tile = Furni {
            id: 77.into(),
            owner_id: 5,
            tile: Some((1, 1).into()),
            class: FurniClass {
                code: "tile_stackmagic1".into(),
                width: 2,
                length: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        let id = tile.id;
        c.when(|| Furniture.with_id(id), Some(tile.clone()));
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 0.0, Some(&tile)).unwrap();
        assert_eq!(p.step(Duration::ZERO), Ok(None));
        // The entire horizontal option is occupied, including its left anchor.
        assert!(c.did(|| Furniture.move_to(id, (4, 2), Direction::East)));
        assert!(!c.did(|| Inventory.place_at(owned.id, target)));
        tile.direction = Direction::East;
        tile.tile = Some((4, 2).into());
        c.when(|| Furniture.with_id(id), Some(tile));
        assert_eq!(p.step(Duration::from_secs(1)), Ok(None));
        assert!(c.did(|| Inventory.place_at(owned.id, target)));
    }

    #[test]
    fn rotated_incoming_sofa_uses_helper_when_only_the_second_square_is_occupied() {
        let (mut c, mut item, mut owned, mut beneath) = setup();
        let target = Tile::from((4, 3));
        c.when(|| Room.height(target), Some(0.0));
        item.rotation = 2;
        item.class_name = "sofa".into();
        owned.class.code = item.class_name.clone();
        owned.class.width = 2;
        owned.class.length = 1;
        beneath.tile = Some((4, 4).into());
        beneath.height = 0.0;
        c.when(|| Furniture.all(), vec![beneath]);
        let tile = Furni {
            id: 77.into(),
            owner_id: 5,
            tile: Some((1, 1).into()),
            class: FurniClass {
                code: "tile_stackmagic1".into(),
                width: 2,
                length: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        c.when(|| Furniture.with_id(tile.id), Some(tile.clone()));
        let mut placement = Placement::new(&item, &owned, (3, 3).into(), 0.0, Some(&tile)).unwrap();
        assert_eq!(placement.step(Duration::ZERO), Ok(None));
        assert!(c.did(|| Furniture.move_to(tile.id, target, Direction::East)));
        assert!(!c.done().iter().any(|s| s.contains("PlaceObject")));
    }

    #[test]
    fn same_height_wired_uses_occupied_anchor_if_no_clear_anchor_exists() {
        let (mut c, mut item, mut owned, mut existing) = setup();
        item.class_name = "wf_act_change_var_val".into();
        owned.class.code = item.class_name.clone();
        existing.class.code = "wf_var_user".into();
        let at = existing.tile.unwrap();
        c.when(|| Furniture.near(at, 0), vec![existing.clone()]);
        let mut tile = existing;
        tile.id = 12.into();
        tile.class.code = "tile_stackmagic".into();
        tile.tile = Some((1, 1).into());
        c.when(|| Furniture.with_id(tile.id), Some(tile.clone()));
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 1.0, Some(&tile)).unwrap();
        assert_eq!(p.step(Duration::ZERO), Ok(None));
        assert!(c.did(|| Furniture.move_to(tile.id, at, Direction::North)));
        assert!(!c.did(|| Inventory.place_at(owned.id, at)));
        // The same layout with natural stacking retains direct placement.
        let mut natural = Placement::new(&item, &owned, (3, 3).into(), 1.0, None).unwrap();
        assert_eq!(natural.step(Duration::ZERO), Ok(None));
        assert!(c.did(|| Inventory.place_at(owned.id, at)));
    }

    #[test]
    fn trigger_parking_excludes_even_a_far_corner_of_the_helper() {
        let (mut c, item, owned, mut tile) = setup();
        tile.class.code = "tile_stackmagic2".into();
        tile.tile = Some((1, 1).into());
        c.when(|| Furniture.with_id(tile.id), Some(tile.clone()));
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 2.0, Some(&tile)).unwrap();
        p.exclude(Some((5, 4).into()));
        assert_eq!(p.step(Duration::ZERO), Ok(None));
        assert!(c.did(|| Furniture.move_to(tile.id, (4, 2), Direction::North)));
        assert!(!c.did(|| Inventory.place_at(owned.id, (4, 3))));

        let mut h = Helper::new(&tile).unwrap();
        h.exclude(Some((4, 3).into()));
        assert!(
            h.prepare_for(Duration::ZERO, (4, 3).into(), 1.0, (1, 1))
                .is_err()
        );
    }

    #[test]
    fn ignored_helper_move_retries_once_without_dropping_an_item() {
        let (mut c, item, owned, mut tile) = setup();
        tile.class.code = "tile_stackmagic".into();
        tile.tile = Some((1, 1).into());
        c.when(|| Furniture.with_id(tile.id), Some(tile.clone()));
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 2.0, Some(&tile)).unwrap();
        for sec in 0..8 {
            c.forget();
            assert_eq!(p.step(Duration::from_secs(sec)), Ok(None));
            assert_eq!(
                c.did(|| Furniture.move_to(tile.id, (4, 3), Direction::North)),
                sec == 0 || sec == 2
            );
            assert!(!c.did(|| Inventory.place_at(owned.id, (4, 3))));
        }
        assert!(p.step(WAIT).is_err());
        assert!(!c.did(|| Inventory.place_at(owned.id, (4, 3))));
    }

    #[test]
    fn staged_trigger_requires_exact_landing_height_class_and_direction_without_redropping() {
        let (mut c, mut item, mut owned, mut f) = setup();
        item.class_name = "wf_trg_says_something".into();
        owned.class.code = item.class_name.clone();
        let mut p = Placement::new(&item, &owned, (3, 3).into(), 1.0, None).unwrap();
        let now = Duration::ZERO;
        assert_eq!(p.step(now), Ok(None));
        p.gone(&owned);
        p.added(&f);
        assert_eq!(p.live(), None);
        f.class = owned.class.clone();
        f.height = 3.4;
        f.direction = Direction::South;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        p.added(&f);
        assert!(p.step(now).unwrap_err().contains("rotation"));
        p.retry();
        f.direction = Direction::North;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        assert!(p.step(now).unwrap_err().contains("Correct it to Z 1.00"));
        p.retry();
        f.height = 1.0;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        assert_eq!(p.step(now), Ok(Some(f.id.number)));
        assert_eq!(
            c.done().iter().filter(|s| s.contains("place_at")).count(),
            1
        );
    }

    #[test]
    fn interrupted_move_cannot_look_like_a_successful_restore() {
        let (mut c, _, _, mut tile) = setup();
        tile.class.code = "tile_stackmagic".to_owned();
        let id = tile.id;
        c.when(|| Furniture.with_id(id), Some(tile.clone()));
        let mut h = Helper::new(&tile).unwrap();
        let dest = (6, 6).into();
        assert!(!h.prepare_for(Duration::ZERO, dest, 2.1, (1, 1)).unwrap());
        assert!(!h.restore(Duration::from_secs(1)).unwrap());
        c.when(
            || Furniture.with_id(id),
            Some(Furni {
                tile: Some(dest),
                ..tile.clone()
            }),
        );
        assert!(!h.restore(Duration::from_secs(2)).unwrap());
        assert!(c.did(|| Furniture.move_to(id, (4, 3), Direction::North)));
        c.when(|| Furniture.with_id(id), Some(tile));
        assert!(h.restore(Duration::from_secs(3)).unwrap());
    }

    #[test]
    fn advertisement_uses_only_background_fields() {
        let fields = advertisement(
            &json!({"imageUrl":"http://example.test/1","offsetX":"-7","clickUrl":"ignored","id":9}),
        )
        .unwrap();
        assert_eq!(
            fields,
            [
                "imageUrl",
                "https://example.test/1",
                "offsetX",
                "-7",
                "offsetY",
                "0",
                "offsetZ",
                "0"
            ]
        );
        assert!(advertisement(&json!({"imageUrl":"file:///local"})).is_err());
    }

    #[test]
    fn supported_stack_sizes_cover_an_edge_without_using_void_or_steps() {
        for (code, w, h) in [
            ("tile_stackmagic", 1, 1),
            ("tile_stackmagic1", 2, 1),
            ("tile_stackmagic2", 2, 2),
            ("tile_stackmagic4x4", 4, 4),
            ("tile_stackmagic6x6", 6, 6),
            ("tile_stackmagic8x8", 8, 8),
        ] {
            let size = stack_size(code).unwrap();
            assert_eq!(size, (w, h));
            let target = (7, 7).into();
            let c = covering(target, size, Direction::North, |tile| {
                (tile.x < 8 && tile.y < 8).then_some(0.0)
            })
            .unwrap();
            assert_eq!(c.anchor, Tile { x: 8 - w, y: 8 - h });
        }
        assert!(stack_size("tile_stackmagic_unknown").is_none());
        let c = covering((3, 4).into(), (2, 1), Direction::North, |t| {
            (t.x == 3 && (3..=4).contains(&t.y)).then_some(0.0)
        })
        .unwrap();
        assert_eq!(c.anchor, Tile { x: 3, y: 3 });
        assert_eq!(c.direction, Direction::East);
        assert!(
            covering((2, 2).into(), (2, 2), Direction::South, |t| Some(
                (t.x + t.y) as f32
            ))
            .is_none()
        );
    }

    #[test]
    fn builders_club_waits_for_the_new_club_id_and_preserves_native_confirmation() {
        let (mut c, item, _, mut f) = setup();
        let offer = Offer {
            page_id: 6,
            offer_id: 18,
            extra: String::new(),
            class: "lamp".into(),
        };
        let mut p = Placement::builder(&item, &offer, (3, 3).into(), 1.0, None).unwrap();
        let now = Duration::ZERO;
        p.step(now).unwrap();
        assert!(c.did(|| {
            Outgoing::BuildersClubPlaceRoomItem.send((6i32, 18i32, "", 4i32, 3i32, 0i32, false))
        }));
        p.added(&f);
        assert_eq!(p.step(now), Ok(None));
        f.id = (i32::MAX - 30).into();
        f.owner_id = 0;
        c.when(|| Furniture.with_id(f.id), Some(f.clone()));
        p.added(&f);
        assert_eq!(p.step(now), Ok(Some(f.id.number)));
    }
}
