//! Draw all controls relative to one tile. Native tile-to-tile lines
//! follow the live stack at each end, even when the preview is in mid-air.
use super::{Mode, Mover};
use plugins::prelude::*;

struct Axes {
    at: Tile,
    height: f32,
    arms: Vec<(usize, Tile)>,
}

// The pointer reports the floor under a sprite. In isometric projection a
// rise of one unit has the same screen displacement as (-1,-1) on the floor.
pub(super) fn floor_point(t: Tile) -> Tile {
    let z = Room.floor_height(t).unwrap_or_default().round() as i32;
    (t.x - z, t.y - z).into()
}

impl Mover {
    fn axes(&self) -> Option<Axes> {
        let start = self.pivot()?;
        let at = self.offset.to(start);
        // Use the preview's landing height, or the base of the selected
        // stack before it has moved. Neighbouring stacks never set the slope.
        let height = self
            .plan
            .moves
            .iter()
            .filter(|s| s.tile == at)
            .map(|s| s.height)
            .min_by(f32::total_cmp)
            .or_else(|| {
                self.selected
                    .values()
                    .filter(|f| f.tile == Some(start))
                    .map(|f| f.height)
                    .min_by(f32::total_cmp)
            })?;
        let lift = (height - Room.floor_height(at).unwrap_or_default()).round() as i32;
        let mut arms = Vec::with_capacity(3);
        // Even at maximum zoom the three arms fit within 100 overlay marks.
        let reach = if Camera.zoom() == Zoom::Sixteen { 1 } else { 2 };
        for (i, (dx, dy)) in [(1, 0), (0, 1), (-1, -1)].into_iter().enumerate() {
            if i == 2 && !self.offset.stack {
                break;
            }
            // Near a wall prefer the direction with a clickable floor behind
            // the button. Keep the axes visible even above the room boundary.
            let n = [reach, -reach, 1, -1]
                .into_iter()
                .find(|n| {
                    Room.floor_height((at.x + dx * n - lift, at.y + dy * n - lift))
                        .is_some()
                })
                .unwrap_or(reach);
            arms.push((
                i,
                Tile {
                    x: dx * n,
                    y: dy * n,
                },
            ));
        }
        Some(Axes { at, height, arms })
    }

    pub(super) fn axis_at(&self, point: Tile) -> Option<usize> {
        let axes = self.axes()?;
        // A fractional elevation can put a button on a seam between tiles.
        axes.arms.iter().find_map(|&(i, d)| {
            let dx = (axes.at.x + d.x - point.x) as f32 - axes.height;
            let dy = (axes.at.y + d.y - point.y) as f32 - axes.height;
            (dx.abs() <= 0.6 && dy.abs() <= 0.6).then_some(i)
        })
    }

    pub(super) fn draw_axes(&self, over: &mut Overlay) {
        let Some(axes) = self.axes() else { return };
        let unit = crate::markers::pixel_unit();
        let top = Room.height(axes.at).unwrap_or_default();
        let base = ((top - axes.height) * unit as f32).round() as i32;
        for &(i, delta) in &axes.arms {
            let right = (delta.x - delta.y) * unit;
            let down = (delta.x + delta.y) * unit / 2;
            let opacity = if matches!(self.mode, Mode::Axis(active,..) if active != i) {
                55
            } else {
                100
            };
            let pressed = matches!(self.mode, Mode::Axis(active, ..) if active == i);
            let button = match (i, pressed) {
                (0, false) => image!("key-x.png"),
                (0, true) => image!("key-x-down.png"),
                (1, false) => image!("key-y.png"),
                (1, true) => image!("key-y-down.png"),
                (_, false) => image!("key-z.png"),
                (_, true) => image!("key-z-down.png"),
            };
            // Overlay images are bottom-centred with a four-pixel gap.
            // A strip spans 16 pixels along the major axis at every zoom.
            let (strip, centre) = match i {
                0 => (image!("axis-x.png"), 11),
                1 => (image!("axis-y.png"), 11),
                _ => (image!("axis-z.png"), 12),
            };
            let parts = right.abs().max(down.abs()) / 16;
            for k in 0..parts {
                let x = right * (2 * k + 1) / (2 * parts);
                let y = down * (2 * k + 1) / (2 * parts);
                over.tile(axes.at)
                    .image(strip.clone())
                    .moved(x, base + y + centre)
                    .opacity(opacity);
            }
            over.tile(axes.at)
                .image(button)
                .moved(right, base + down + 18)
                .opacity(opacity);
        }
        over.tile(axes.at)
            .image(image!("axis-hub.png"))
            .moved(0, base + 10);
    }
}
