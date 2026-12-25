//! The selection uses room coordinates, with both endpoints included.
use plugins::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub min: Tile,
    pub max: Tile,
}

impl Area {
    pub fn between(a: Tile, b: Tile) -> Self {
        Self {
            min: (a.x.min(b.x), a.y.min(b.y)).into(),
            max: (a.x.max(b.x), a.y.max(b.y)).into(),
        }
    }

    pub fn parse(words: &str) -> Result<Self, String> {
        let usage = "Use :copyarea 4 3 8 6 with the two corners of your area.";
        let mut words = words.split_whitespace();
        let mut number = || {
            words
                .next()
                .and_then(|v| v.parse::<i32>().ok())
                .ok_or(usage)
        };
        let a = (number()?, number()?).into();
        let b = (number()?, number()?).into();
        if words.next().is_some() {
            return Err(usage.into());
        }
        Ok(Self::between(a, b))
    }

    pub fn validate(self, room: &RoomInfo) -> Result<(), String> {
        if self.min.x < 0 || self.min.y < 0 || self.max.x >= room.width || self.max.y >= room.length
        {
            return Err(format!(
                "Choose corners inside this {} × {} room. Coordinates start at 0.",
                room.width, room.length
            ));
        }
        Ok(())
    }

    pub fn contains(self, tile: Tile) -> bool {
        (self.min.x..=self.max.x).contains(&tile.x) && (self.min.y..=self.max.y).contains(&tile.y)
    }

    fn width(self) -> i32 {
        self.max.x - self.min.x + 1
    }
    fn height(self) -> i32 {
        self.max.y - self.min.y + 1
    }

    pub fn label(self) -> String {
        if self.min == self.max {
            return format!("1 tile at ({}, {})", self.min.x, self.min.y);
        }
        format!(
            "{} × {} tiles   ({}, {}) to ({}, {})",
            self.width(),
            self.height(),
            self.min.x,
            self.min.y,
            self.max.x,
            self.max.y
        )
    }

    pub fn draw(self, over: &mut Overlay) {
        self.draw_with_limit(over, 400)
    }

    pub fn draw_with_limit(self, over: &mut Overlay, fill_limit: i32) {
        let a = self.min;
        let c = self.max;
        let b = Tile { x: c.x, y: a.y };
        let d = Tile { x: a.x, y: c.y };
        let accent = Color::rgb(72, 215, 253);
        // Keep below the SDK's 500-mark cap even for an entire large room.
        if self.width() * self.height() <= fill_limit {
            for x in a.x..=c.x {
                for y in a.y..=c.y {
                    let edge = x == a.x || x == c.x || y == a.y || y == c.y;
                    over.tile((x, y))
                        .paint(accent)
                        .opacity(if edge { 43 } else { 20 });
                }
            }
        } else {
            for corner in [a, b, c, d] {
                over.tile(corner).paint(accent).opacity(65);
            }
        }
        if self.width() == 1 || self.height() == 1 {
            if a != c {
                over.tile(a).line_to(c).color(accent).width(2);
            }
        } else {
            for (from, to) in [(a, b), (b, c), (c, d), (d, a)] {
                over.tile(from).line_to(to).color(accent).width(2);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    First,
    Opposite(Tile),
    Ready(Area),
}

#[derive(Clone, Copy)]
pub(crate) struct Picker {
    pub room: i32,
    pub duplicate: Option<Duplicate>,
    pub pick: Pick,
    pub expires: Duration,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Duplicate {
    Tile,
    Area,
}

impl Picker {
    pub fn new(room: i32) -> Self {
        Self {
            room,
            duplicate: None,
            pick: Pick::First,
            expires: Clock.open_for() + Duration::from_secs(120),
        }
    }

    pub fn choose(&mut self, target: &Target, tile: Option<Tile>) -> bool {
        if matches!(self.pick, Pick::Ready(_)) {
            return false;
        }
        let tile = match target {
            Target::Tile(t) => Some(*t),
            Target::Furni(f) if !f.id.on_wall => f.tile,
            Target::Window | Target::Wall | Target::Furni(_) => None,
            _ => tile,
        };
        let Some(tile) = tile else { return false };
        self.pick = match self.pick {
            Pick::First if self.duplicate == Some(Duplicate::Tile) => {
                Pick::Ready(Area::between(tile, tile))
            }
            Pick::First => Pick::Opposite(tile),
            Pick::Opposite(first) => Pick::Ready(Area::between(first, tile)),
            Pick::Ready(_) => return false,
        };
        self.expires = Clock.open_for() + Duration::from_secs(120);
        true
    }

    pub fn draw(&self, over: &mut Overlay) {
        let hint = match self.pick {
            Pick::First if self.duplicate == Some(Duplicate::Tile) => {
                "Click the stack to copy".to_string()
            }
            Pick::First => "Click the first corner".to_string(),
            Pick::Opposite(first) => {
                let other = Furniture
                    .under_pointer()
                    .and_then(|f| f.tile)
                    .or_else(|| Pointer.tile());
                let area = Area::between(first, other.unwrap_or(first));
                area.draw(over);
                over.tile(first)
                    .text("1")
                    .background(Color::rgb(14, 79, 103))
                    .moved(0, -12);
                format!(
                    "Click the opposite corner. {} x {}",
                    area.width(),
                    area.height()
                )
            }
            Pick::Ready(area) => {
                area.draw(over);
                format!("{} x {} selected.", area.width(), area.height())
            }
        };
        over.corner(Corner::TopLeft)
            .text(format!("{hint}  Esc clears the selection."))
            .background(Color::rgb(18, 53, 70));
    }
}
