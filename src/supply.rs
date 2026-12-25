use crate::{
    club::{Club, Offer},
    placement::{self, Placement},
    preset::{Location, Place, Preset},
};
use plugins::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

pub const SOURCES: [&str; 4] = [
    "Inventory only",
    "Prefer inventory",
    "Prefer Builders' Club",
    "Builders' Club only",
];
pub const SPARE: &str = "Drop a spare";
pub const EXISTING: &str = "Use a stack tile in the room";
pub const NATURAL: &str = "Don't use a stack tile";
pub const HELPERS: [&str; 3] = [SPARE, EXISTING, NATURAL];

pub fn stacking_label(helper: &str) -> &'static str {
    match helper {
        "Natural stacking" | NATURAL => NATURAL,
        "Choose in room" | EXISTING => EXISTING,
        _ => SPARE,
    }
}
pub const SIZES: [(&str, &str); 6] = [
    ("1 × 1", "tile_stackmagic"),
    ("1 × 2", "tile_stackmagic1"),
    ("2 × 2", "tile_stackmagic2"),
    ("4 × 4", "tile_stackmagic4x4"),
    ("6 × 6", "tile_stackmagic6x6"),
    ("8 × 8", "tile_stackmagic8x8"),
];

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    #[default]
    Owned,
    PreferOwned,
    PreferClub,
    Club,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub source: Source,
    pub stack: Option<&'static str>,
    pub drop_spare: bool,
}

impl Source {
    pub fn parse(source: &str) -> Self {
        match SOURCES.iter().position(|v| *v == source) {
            Some(1) => Source::PreferOwned,
            Some(2) => Source::PreferClub,
            Some(3) => Source::Club,
            _ => Source::Owned,
        }
    }

    pub fn picker(ui: &mut Ui, setting: &mut String) {
        ui.pick_text("Furniture source", setting, &SOURCES.map(String::from));
    }
}

impl Options {
    pub fn from_settings(source: &str, helper: &str, size: &str) -> Self {
        let source = Source::parse(source);
        let code = SIZES
            .iter()
            .find(|(s, _)| *s == size)
            .unwrap_or(&SIZES[0])
            .1;
        let helper = stacking_label(helper);
        let drop_spare = helper == SPARE;
        Self {
            source,
            stack: (helper != NATURAL).then_some(code),
            drop_spare,
        }
    }
    pub fn spare(self) -> Option<&'static str> {
        self.stack.filter(|_| self.drop_spare)
    }
    pub fn stack_label(self) -> &'static str {
        SIZES
            .iter()
            .find(|v| Some(v.1) == self.stack)
            .map_or("", |v| v.0)
    }
}

pub enum Supply {
    Owned(OwnedFurni),
    Club(Offer),
}

impl Supply {
    pub fn start(
        &self,
        item: &Place,
        origin: Tile,
        base: f32,
        helper: Option<&Furni>,
    ) -> Result<Placement, String> {
        match self {
            Self::Owned(owned) => Placement::new(item, owned, origin, base, helper),
            Self::Club(offer) => Placement::builder(item, offer, origin, base, helper),
        }
    }
}

#[derive(Default)]
pub struct Stock {
    owned: BTreeMap<String, Vec<OwnedFurni>>,
    pub needed: BTreeMap<String, usize>,
}

impl Stock {
    pub fn count(p: &Preset, options: Options) -> Self {
        let mut s = Self::default();
        for f in &p.furni {
            *s.needed.entry(f.class_name.clone()).or_default() += 1;
        }
        if let Some(code) = options.spare() {
            *s.needed.entry(code.into()).or_default() += 1
        }
        s
    }
    pub fn add(&mut self, items: Vec<OwnedFurni>) {
        let mut seen = BTreeSet::new();
        for f in items {
            if !f.class.on_wall && self.needed.contains_key(&f.class.code) && seen.insert(f.id) {
                self.owned.entry(f.class.code.clone()).or_default().push(f)
            }
        }
    }
    pub fn wanted(&self, source: Source) -> BTreeSet<String> {
        self.needed
            .iter()
            .filter(|(code, n)| match source {
                Source::Owned => false,
                Source::PreferOwned => self.owned.get(*code).map_or(0, Vec::len) < **n,
                Source::PreferClub | Source::Club => true,
            })
            .map(|(code, _)| code.clone())
            .collect()
    }
    // A shortage leaves the stock intact so the user can preview a subset
    // without another inventory lookup or BC catalog scan.
    pub fn allocate(&mut self, p: &Preset, options: Options, club: &Club) -> Result<Cart, String> {
        // Reserve scarce Club capacity for items with no inventory fallback.
        let mut cart = Cart::default();
        let mut offers = BTreeMap::new();
        let mut optional = Vec::new();
        let mut capacity = if options.source == Source::Owned {
            0
        } else {
            club.remaining().unwrap_or(usize::MAX)
        };
        let mut shortages = BTreeMap::new();
        // A temporary helper must not consume the last loan at the expense
        // of a piece of the layout. Inventory fallbacks still come last.
        let spare = options.spare();
        let regular = self
            .needed
            .iter()
            .filter(|(code, _)| Some(code.as_str()) != spare);
        let helper = spare.and_then(|code| self.needed.get_key_value(code));
        for (code, &number) in regular.chain(helper) {
            let held = if options.source == Source::Club {
                0
            } else {
                self.owned.get(code).map_or(0, Vec::len)
            };
            let short = number.saturating_sub(held);
            let available = options.source != Source::Owned && club.offer(code).is_some();
            let bc = if available { short.min(capacity) } else { 0 };
            capacity -= bc;
            if short > bc {
                if available {
                    cart.capacity_shortage += short - bc;
                }
                let count = short - bc;
                let missing = count - usize::from(spare == Some(code.as_str()));
                if missing > 0 {
                    shortages.insert(code.as_str(), missing);
                }
                if options.spare() == Some(code.as_str()) {
                    cart.spare_missing = true;
                    let size = options.stack_label();
                    cart.missing.push(if count == 1 {
                        format!("{size} stack tile")
                    } else {
                        format!("{count} stack tiles ({size})")
                    });
                } else {
                    cart.missing.push(format!("{count} × {code}"));
                }
            }
            if available {
                offers.insert(code.clone(), bc);
                if options.source == Source::PreferClub {
                    optional.push((code, number - short))
                }
            }
        }
        if !cart.missing.is_empty() {
            // Keep the first available copies in file order. IDs distinguish
            // identical pieces selected by different WIRED boxes.
            for f in p.furni.iter().rev() {
                if let Some(n) = shortages.get_mut(f.class_name.as_str())
                    && *n > 0
                {
                    cart.unavailable.insert(f.id);
                    *n -= 1;
                }
            }
            return Ok(cart);
        }
        for (code, want) in optional {
            let extra = want.min(capacity);
            capacity -= extra;
            *offers.get_mut(code).unwrap() += extra;
        }
        let mut pick = |code: &str| -> Result<Supply, String> {
            if let Some(n) = offers.get_mut(code)
                && *n > 0
            {
                *n -= 1;
                cart.club_count += 1;
                return Ok(Supply::Club(
                    club.offer(code)
                        .ok_or("Club item is no longer available.")?
                        .clone(),
                ));
            }
            cart.own_count += 1;
            self.owned
                .get_mut(code)
                .and_then(|v| v.pop())
                .map(Supply::Owned)
                .ok_or_else(|| format!("Missing {code}. Refresh inventory."))
        };
        let mut class_sizes = BTreeMap::new();
        for item in &p.furni {
            let src = pick(&item.class_name)?;
            let (mut width, mut length) = match &src {
                Supply::Owned(f) => (f.class.width.max(1), f.class.length.max(1)),
                Supply::Club(_) => {
                    *class_sizes
                        .entry(item.class_name.clone())
                        .or_insert_with(|| {
                            Furniture
                                .class_named(&item.class_name)
                                .map(|c| (c.width.max(1), c.length.max(1)))
                                .unwrap_or((1, 1))
                        })
                }
            };
            cart.sizes.push((i32::from(width), i32::from(length)));
            if matches!(item.rotation % 4, 1 | 2) {
                std::mem::swap(&mut width, &mut length)
            }
            cart.width = cart.width.max(item.location.x + i32::from(width));
            cart.height = cart.height.max(item.location.y + i32::from(length));
            for dx in 0..i32::from(width) {
                for dy in 0..i32::from(length) {
                    if dx + dy > 0 {
                        cart.extra_floor.insert(Tile {
                            x: item.location.x + dx,
                            y: item.location.y + dy,
                        });
                    }
                }
            }
            cart.anchors.insert(Tile {
                x: item.location.x,
                y: item.location.y,
            });
            cart.items.push(src);
        }
        if let Some(code) = options.spare() {
            cart.spare = Some(pick(code)?);
        }
        Ok(cart)
    }
}

#[derive(Default)]
pub struct Cart {
    pub items: Vec<Supply>,
    /// Unrotated dimensions in preset order for temporary snapshot positions.
    pub sizes: Vec<(i32, i32)>,
    pub own_count: usize,
    pub club_count: usize,
    pub capacity_shortage: usize,
    pub width: i32,
    pub height: i32,
    pub anchors: BTreeSet<Tile>,
    pub extra_floor: BTreeSet<Tile>,
    pub spare: Option<Supply>,
    pub missing: Vec<String>,
    pub unavailable: BTreeSet<i32>,
    pub spare_missing: bool,
}

pub fn helper_item(code: &str) -> Result<Place, String> {
    placement::stack_size(code).ok_or("Unknown stack tile size.")?;
    Ok(Place {
        id: 0,
        class_name: code.into(),
        name: code.into(),
        rotation: 0,
        state: None,
        location: Location { x: 0, y: 0, z: 0.0 },
    })
}
