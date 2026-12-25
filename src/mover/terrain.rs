//! The SDK's Room.height reports the surface but omits the stackable flag.
//! Remember the room's own height map and incremental changes, read-only.
use plugins::prelude::*;

#[derive(Default)]
pub(super) struct Terrain {
    width: usize,
    cells: Vec<u16>,
}

impl Terrain {
    pub fn receive(&mut self, p: &PacketIn) -> bool {
        let b = &p.body;
        match p.name {
            Incoming::HeightMap => {
                *self = Self::default();
                if b.len() < 8 {
                    return true;
                }
                let width = u32::from_be_bytes(b[0..4].try_into().unwrap()) as usize;
                let count = u32::from_be_bytes(b[4..8].try_into().unwrap()) as usize;
                if width == 0
                    || width > 1024
                    || count > 1024 * 1024
                    || !count.is_multiple_of(width)
                    || b.len() != 8 + count * 2
                {
                    return true;
                }
                self.width = width;
                self.cells = b[8..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| u16::from_be_bytes([p[0], p[1]]))
                    .collect();
            }
            Incoming::HeightMapUpdate => {
                if b.is_empty() || b.len() != 1 + b[0] as usize * 4 {
                    *self = Self::default();
                    return true;
                }
                for v in b[1..].as_chunks::<4>().0 {
                    let x = v[0] as usize;
                    if x < self.width
                        && let Some(cell) = self.cells.get_mut(v[1] as usize * self.width + x)
                    {
                        *cell = u16::from_be_bytes([v[2], v[3]]);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    pub fn known(&self) -> bool {
        !self.cells.is_empty()
    }

    pub fn blocked(&self, t: Tile) -> Option<bool> {
        if t.x < 0 || t.y < 0 || t.x as usize >= self.width {
            return None;
        }
        let v = *self.cells.get(t.y as usize * self.width + t.x as usize)?;
        // 1.1.7 normally uses bit 14. Reject negative/void cells too.
        Some(v & 0xc000 != 0)
    }
}
