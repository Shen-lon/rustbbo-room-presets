//! Optional numeric labels. The client handles all furniture rendering.
use crate::preset::Place;
use plugins::prelude::*;
use std::collections::BTreeMap;

struct Height {
    at: Tile,
    z: f32,
    down: i32,
    screen_x: f32,
    screen_y: f32,
}

// A change of one tile in Z projects to 32 pixels at normal zoom.
// The client mirrors both coordinates, including vertical displacements.
pub(crate) fn pixel_unit() -> i32 {
    let unit = match Camera.zoom() {
        Zoom::Half => 16,
        Zoom::Double => 64,
        Zoom::Four => 128,
        Zoom::Eight => 256,
        Zoom::Sixteen => 512,
        _ => 32,
    };
    if Camera.is_mirrored() { -unit } else { unit }
}

pub fn draw(over: &mut Overlay, items: &[Place], origin: Tile, base: f32) {
    let unit = pixel_unit() as f32;
    let mut stacks = BTreeMap::new();
    let mut positions = Vec::with_capacity(items.len());
    for item in items {
        let pos = &item.location;
        let at = Tile {
            x: origin.x + pos.x,
            y: origin.y + pos.y,
        };
        // Text drawn at a tile is relative to the live stack, not the floor.
        let top = *stacks.entry(at).or_insert_with(|| {
            Room.height(at)
                .or_else(|| Room.floor_height(at))
                .filter(|h| h.is_finite())
                .unwrap_or(base)
        });
        let z = base + pos.z;
        positions.push(Height {
            at,
            z,
            down: ((top - z) * unit).round() as i32,
            screen_x: (pos.x - pos.y) as f32 * unit,
            screen_y: ((pos.x + pos.y) as f32 / 2.0 - z) * unit,
        });
    }
    positions.sort_by(|a, b| {
        (a.at.x + a.at.y)
            .cmp(&(b.at.x + b.at.y))
            .then_with(|| a.z.total_cmp(&b.z))
    });
    let mut labels: Vec<&Height> = Vec::new();
    for p in positions.iter().rev() {
        if labels.iter().any(|q| {
            (q.screen_x - p.screen_x).abs() < 32.0 && (q.screen_y - p.screen_y).abs() < 15.0
        }) {
            continue;
        }
        let value = format!("{:.2}", p.z);
        over.tile(p.at)
            .text(value.trim_end_matches('0').trim_end_matches('.'))
            .moved(0, p.down.saturating_add(13))
            .opacity(95);
        labels.push(p);
    }
}
