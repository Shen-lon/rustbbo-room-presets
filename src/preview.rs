//! Local-only import preview and the destination shared by clicks and typed coordinates.
use crate::{
    preset::Place,
    style::{Handles, Style},
    supply::Cart,
};
use plugins::prelude::*;

// Keep the full overlay at the limit. Never show just part of a preset.
const GHOST_LIMIT: usize = 200;

pub fn use_ghosts(items: &[Place]) -> bool {
    (1..GHOST_LIMIT).contains(&items.len()) && items.iter().all(|p| p.class_name.len() <= 500)
}

pub fn under_pointer() -> Option<Tile> {
    Furniture
        .under_pointer()
        .and_then(|f| f.tile)
        .or_else(|| Pointer.tile())
}

#[derive(Default)]
pub struct Ghosts {
    shown: Option<Shown>,
    scan: Option<FloorScan>,
}

struct Shown {
    origin: Tile,
    floor: f32,
    flat: bool,
    handles: Handles,
}

struct FloorScan {
    origin: Tile,
    checked: i32,
    lowest: f32,
}

/// Hover and placement both measure saved offsets from the lowest floor
/// in the whole layout. A gap is valid only outside furniture footprints.
pub fn floor_at(cart: &Cart, origin: Tile, index: i32) -> Result<Option<f32>, String> {
    let rel = Tile {
        x: index % cart.width,
        y: index / cart.width,
    };
    let tile = Tile {
        x: origin.x + rel.x,
        y: origin.y + rel.y,
    };
    let floor = Room
        .floor_height(tile)
        .filter(|v| v.is_finite() && *v >= 0.0);
    if floor.is_none() && (cart.anchors.contains(&rel) || cart.extra_floor.contains(&rel)) {
        return Err(format!(
            "No floor at ({}, {}). Choose another location.",
            tile.x, tile.y
        ));
    }
    Ok(floor)
}

impl Ghosts {
    pub fn repaint(&mut self, style: Style) {
        if let Some(shown) = &mut self.shown {
            shown.handles.repaint(style);
        }
    }

    fn remove_shown(&mut self) {
        if let Some(shown) = self.shown.take() {
            shown.handles.remove();
        }
    }

    pub fn clear(&mut self) {
        self.scan = None;
        self.remove_shown();
    }

    pub fn show(
        &mut self,
        origin: Tile,
        items: &[Place],
        cart: &Cart,
        pinned: Option<f32>,
        flat: bool,
        style: Style,
    ) {
        // Reuse a completed terrain scan when the user just moves the
        // opacity slider. Identical frames leave native animations running.
        let previous = self.shown.as_ref().filter(|s| s.origin == origin);
        let floor = pinned.or_else(|| previous.map(|s| s.floor));
        if let Some(old) = previous
            && old.flat == flat
            && floor == Some(old.floor)
        {
            self.repaint(style);
            return;
        }
        if self.scan.as_ref().is_some_and(|s| s.origin != origin) {
            self.scan = None;
        }
        if style.paint().is_none() {
            // No need to create hidden furniture at a new destination.
            self.clear();
            return;
        }
        let base = if let Some(base) = floor {
            base
        } else {
            // Bound work per tick even for a sparse layout covering a large room.
            let scan = self.scan.get_or_insert(FloorScan {
                origin,
                checked: 0,
                lowest: f32::INFINITY,
            });
            let size = cart.width * cart.height;
            for index in scan.checked..(scan.checked + 512).min(size) {
                match floor_at(cart, origin, index) {
                    Ok(Some(h)) => scan.lowest = scan.lowest.min(h),
                    Ok(None) => (),
                    Err(_) => {
                        self.clear();
                        return;
                    }
                }
                scan.checked += 1;
            }
            if scan.checked < size || !scan.lowest.is_finite() {
                self.remove_shown();
                return;
            }
            scan.lowest
        };
        self.scan = None;
        let mut ghosts = Vec::with_capacity(items.len());
        for item in items {
            let tile = Tile {
                x: origin.x + item.location.x,
                y: origin.y + item.location.y,
            };
            let direction = Direction::ALL[item.rotation as usize];
            // The SDK resolves the code to its native class, art and animation.
            let mut ghost = Ghost::new(&item.class_name, tile)
                .direction(direction)
                .state(item.preview_state());
            if !flat {
                ghost = ghost.height(base + item.location.z);
            }
            ghosts.push(ghost);
        }
        let mut handles = self.shown.take().map(|old| old.handles).unwrap_or_default();
        handles.update(ghosts, style);
        self.shown = Some(Shown {
            origin,
            floor: base,
            flat,
            handles,
        });
    }

    pub fn at(&self) -> Option<Tile> {
        self.shown.as_ref().map(|s| s.origin)
    }

    pub fn base(&self, origin: Tile) -> Option<f32> {
        let s = self.shown.as_ref()?;
        (s.origin == origin && !s.flat && s.handles.visible()).then_some(s.floor)
    }
}

pub fn tile(x: &str, y: &str) -> Result<Tile, String> {
    let coord = |value: &str| {
        value
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|n| (0..1024).contains(n))
    };
    match (coord(x), coord(y)) {
        (Some(x), Some(y)) => Ok(Tile { x, y }),
        _ => Err("Enter whole numbers for X and Y, starting at 0.".into()),
    }
}

/// Plugin filenames cannot contain whitespace, commas or parentheses.
pub fn command(words: &str) -> Result<(&str, Option<Tile>), String> {
    let usage = "Use :importpreset my-room.json 4 3 or :importpreset 4 3.";
    let words = words.trim();
    if words.is_empty() {
        return Ok(("", None));
    }
    let (name, args) = if let Some((name, args)) = words.split_once('(') {
        (name.trim(), args.strip_suffix(')').ok_or(usage)?.trim())
    } else {
        let mut parts = words.split_whitespace();
        let first = parts.next().unwrap();
        let rest = words[first.len()..].trim();
        if first.contains(',')
            || (!rest.is_empty() && first.parse::<i32>().is_ok() && parts.count() == 1)
        {
            ("", words)
        } else if rest.is_empty() {
            return Ok((first, None));
        } else {
            (first, rest)
        }
    };
    let coords = if let Some((x, y)) = args.split_once(',') {
        tile(x, y)?
    } else {
        let mut parts = args.split_whitespace();
        let coords = tile(parts.next().ok_or(usage)?, parts.next().ok_or(usage)?)?;
        if parts.next().is_some() {
            return Err(usage.into());
        }
        coords
    };
    Ok((name, Some(coords)))
}
