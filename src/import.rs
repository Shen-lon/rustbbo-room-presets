//! Paste preview, source checks and one-click placement.
use crate::{
    area::Area,
    club::Club,
    errors,
    placement::{self, Placement},
    plan,
    preset::Preset,
    preview::{self, Ghosts},
    reader::Reader,
    restore::{Recipe, Run},
    staging::Staging,
    style::Style,
    supply::{self, Cart, Options, Source, Stock},
};
use plugins::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Reading,
    Plan,
    Prepare,
    Validate,
    Inventory,
    Stock,
    Club,
    Allocate,
    Missing,
    Partial,
    Preview,
    Check,
    Ready,
    Drop,
    Run,
    Return,
    End,
}
#[derive(Clone, Copy, PartialEq)]
enum Picking {
    None,
    Origin,
    Helper,
    Spare,
    Area,
}

// Keep the full layout available for a new check or a change of source.
// The active preset and recipe always describe exactly the previewed items.
struct Partial {
    original: Preset,
    recipe: Recipe,
    options: Options,
    items: usize,
    settings: usize,
    no_spare: bool,
}

/// The last fully validated document. Never cache room IDs assigned during a
/// paste, the cart, the destination, trigger staging or the temporary tile.
pub(crate) struct Prepared {
    room: i32,
    keep_links: bool,
    bytes: Vec<u8>,
    preset: Preset,
    recipe: Recipe,
}

pub(crate) struct Import {
    room: i32,
    options: Options,
    keep_links: bool,
    file: String,
    stage: Stage,
    message: String,
    reader: Option<Reader>,
    validated: Option<Vec<u8>>,
    reusing: bool,
    repeat: bool,
    finished: bool,
    preset: Preset,
    plan: Option<plan::Plan>,
    recipe: Recipe,
    inventory: Vec<OwnedFurni>,
    stock: Stock,
    inventory_wait: Option<Duration>,
    cart: Cart,
    partial: Option<Box<Partial>>,
    club_status: String,
    estimated_usage: Option<i32>,
    picker: Picking,
    expires: Duration,
    anchor: Option<Tile>,
    requested: Option<Tile>,
    coords: [String; 2],
    ghosts: Ghosts,
    flat_ghosts: bool,
    show_options: bool,
    show_heights: bool,
    checked: i32,
    base: f32,
    helper: Option<Furni>,
    parking: Option<Tile>,
    staging: Option<Staging>,
    dropping: Option<Placement>,
    run: Option<Run>,
    picking_up: Option<(FurniId, Duration)>,
}

pub(crate) fn allowed(info: &RoomInfo) -> bool {
    info.can_build() && Wired.can_edit()
}

impl Import {
    pub fn new(
        info: RoomInfo,
        options: Options,
        file: String,
        bytes: Vec<u8>,
        keep_links: bool,
        cached: Option<Box<Prepared>>,
    ) -> Result<Self, String> {
        let cached =
            cached.filter(|p| p.room == info.id && p.keep_links == keep_links && p.bytes == bytes);
        let reusing = cached.is_some();
        let (reader, validated, preset, recipe) = match cached {
            Some(p) => (None, Some(bytes), p.preset, p.recipe),
            None => (
                Some(Reader::new(bytes)?),
                None,
                Preset::default(),
                Recipe::default(),
            ),
        };
        Ok(Self {
            room: info.id,
            options,
            keep_links,
            file,
            stage: if reusing {
                Stage::Inventory
            } else {
                Stage::Reading
            },
            message: String::new(),
            reader,
            validated,
            reusing,
            repeat: false,
            finished: false,
            preset,
            plan: None,
            recipe,
            inventory: Vec::new(),
            stock: Stock::default(),
            inventory_wait: None,
            cart: Cart::default(),
            partial: None,
            club_status: String::new(),
            estimated_usage: None,
            picker: Picking::None,
            expires: Duration::ZERO,
            anchor: None,
            requested: None,
            coords: Default::default(),
            ghosts: Ghosts::default(),
            flat_ghosts: false,
            show_options: false,
            show_heights: false,
            checked: 0,
            base: f32::INFINITY,
            helper: None,
            parking: None,
            staging: None,
            dropping: None,
            run: None,
            picking_up: None,
        })
    }

    pub fn into_prepared(mut self) -> Option<Box<Prepared>> {
        let bytes = self.validated.take()?;
        // A partial paste must never replace the complete document.
        let (preset, recipe) = match self.partial.take() {
            Some(part) => (part.original, part.recipe),
            None => (self.preset, self.recipe),
        };
        Some(Box::new(Prepared {
            room: self.room,
            keep_links: self.keep_links,
            bytes,
            preset,
            recipe,
        }))
    }

    pub fn resume(&mut self, club: &mut Club) -> Result<(), String> {
        if !self.reusing {
            return Ok(());
        }
        self.refresh(club);
        self.preset.check_outside()?;
        self.reusing = true;
        // A warm paste usually reaches the preview in the click event itself.
        // Split large jobs across ticks to respect the Wasm instruction budget.
        if self.preset.furni.len() <= 200
            && self
                .validated
                .as_ref()
                .is_some_and(|b| b.len() <= 128 * 1024)
        {
            for _ in 0..3 {
                let stage = self.stage;
                if !matches!(stage, Stage::Inventory | Stage::Stock | Stage::Allocate) {
                    break;
                }
                self.step(club)?;
                if self.stage == stage || self.inventory.len() > 1024 {
                    break;
                }
            }
        }
        Ok(())
    }

    fn can_change_source(&self) -> bool {
        !matches!(
            self.stage,
            Stage::Drop | Stage::Run | Stage::Return | Stage::End
        )
    }

    fn complete(&self) -> bool {
        self.stage == Stage::End
            && self.finished
            && self.validated.is_some()
            && self.picking_up.is_none()
            && self
                .run
                .as_ref()
                .is_some_and(|r| !r.stopping && r.skipped == 0)
    }

    // Keep the original document, but never carry over the first run's IDs,
    // confirmations, helper, trigger staging, or position.
    fn again(&mut self, club: &mut Club) {
        if !self.complete() {
            return;
        }
        self.run = None;
        self.finished = false;
        self.estimated_usage = None;
        self.coords = Default::default();
        self.requested = None;
        self.reusing = true;
        if let Err(why) = self.resume(club) {
            self.message = why;
            self.end();
        }
    }

    // A one-time fallback for a missing spare isn't a change to the user's
    // selection. Compare the controls against the original request.
    fn selected_options(&self) -> Options {
        self.partial
            .as_ref()
            .map_or(self.options, |part| part.options)
    }

    // Both the global settings window and the import window can be open.
    // Never leave a job checking a stale source or confirming a stale cart.
    pub fn sync_options(&mut self, options: Options, club: &mut Club) {
        if self.selected_options() == options || !self.can_change_source() {
            return;
        }
        if let Some(full) = &mut self.partial {
            full.options = options;
            self.refresh(club);
            return;
        }
        self.options = options;
        if !matches!(
            self.stage,
            Stage::Reading | Stage::Plan | Stage::Prepare | Stage::Validate
        ) {
            self.refresh(club);
        }
    }

    fn refresh(&mut self, club: &mut Club) {
        self.reusing = false;
        if let Some(full) = self.partial.take() {
            self.preset = full.original;
            self.recipe = full.recipe;
            self.plan = None;
            self.options = full.options;
        }
        club.cancel();
        self.clear_ghosts();
        self.club_status.clear();
        self.message.clear();
        self.inventory_wait = None;
        self.inventory.clear();
        self.cart = Cart::default();
        self.picker = Picking::None;
        self.anchor = None;
        self.parking = None;
        self.staging = None;
        self.helper = None;
        self.stock = Stock::count(&self.preset, self.options);
        self.stage = Stage::Inventory;
    }

    fn prepare_partial(&mut self) -> Result<(), String> {
        let missing = &self.cart.unavailable;
        if missing.len() >= self.preset.furni.len() {
            return Err("No items are available to paste.".into());
        }
        let (available, settings) = self.recipe.available(&self.preset, missing);
        self.partial = Some(Box::new(Partial {
            original: std::mem::replace(&mut self.preset, available),
            recipe: std::mem::take(&mut self.recipe),
            options: self.options,
            items: missing.len(),
            settings,
            no_spare: self.cart.spare_missing,
        }));
        self.message.clear();
        self.stage = Stage::Plan;
        Ok(())
    }

    fn partial_note(&self) -> String {
        let Some(part) = &self.partial else {
            return String::new();
        };
        let mut note = String::new();
        if part.items > 0 {
            note = format!("Skipping {}", crate::count(part.items, "missing item"));
            if part.settings > 0 {
                note.push_str(&format!(
                    " and {}",
                    crate::count(part.settings, "WIRED setup")
                ));
            }
            note.push('.');
            if self.recipe.trigger_count > 0 {
                note.push_str(" Triggers stay parked for review.");
            }
        }
        if part.no_spare {
            if !note.is_empty() {
                note.push(' ');
            }
            note.push_str(if self.options.stack.is_some() {
                "Using a room stack tile."
            } else {
                "Using natural stacking."
            });
        }
        note
    }

    pub fn refresh_catalog(&mut self, club: &mut Club) {
        if (self.partial.is_some() && self.can_change_source())
            || matches!(
                self.stage,
                Stage::Club
                    | Stage::Partial
                    | Stage::Missing
                    | Stage::Allocate
                    | Stage::Check
                    | Stage::Preview
                    | Stage::Ready
            )
        {
            self.refresh(club);
        }
    }

    fn area(&self, origin: Tile) -> Area {
        Area::between(
            origin,
            (
                origin.x + self.cart.width - 1,
                origin.y + self.cart.height - 1,
            )
                .into(),
        )
    }

    fn pick(&mut self, mode: Picking) {
        self.picker = mode;
        self.expires = Clock.open_for() + Duration::from_secs(120);
        self.message.clear();
        if mode == Picking::Origin {
            self.clear_ghosts();
            self.anchor = None;
            self.parking = None;
            self.staging = None;
            self.helper = None;
            self.stage = Stage::Preview;
        }
    }

    pub fn escape(&mut self) -> bool {
        if !self.in_preview() || (self.picker == Picking::None && self.anchor.is_none()) {
            return false;
        }
        self.pick(Picking::Origin);
        self.picker = Picking::None;
        true
    }

    pub fn in_preview(&self) -> bool {
        matches!(self.stage, Stage::Preview | Stage::Check | Stage::Ready)
    }

    pub fn placing(&self) -> bool {
        matches!(self.stage, Stage::Run | Stage::Drop | Stage::Return)
    }

    pub fn clear_ghosts(&mut self) {
        self.ghosts.clear();
    }

    fn preview_origin(&self) -> Option<Tile> {
        if self.picker == Picking::Origin {
            preview::under_pointer()
        } else {
            self.anchor
        }
    }

    pub fn repaint(&mut self, style: Style) {
        self.ghosts.repaint(style);
    }

    fn update_ghosts(&mut self, info: &RoomInfo, style: Style) {
        if self.stage == Stage::Check || !preview::use_ghosts(&self.preset.furni) {
            return;
        }
        let Some(origin) = self
            .preview_origin()
            .filter(|&t| self.area(t).validate(info).is_ok())
        else {
            self.clear_ghosts();
            return;
        };
        let pinned = (self.stage == Stage::Ready).then_some(self.base);
        self.ghosts.show(
            origin,
            &self.preset.furni,
            &self.cart,
            pinned,
            self.flat_ghosts,
            style,
        );
    }

    // Chat can specify an origin before a file is chosen or while the
    // importer is still loading. Always run the same checks as a room click.
    pub fn request_origin(&mut self, tile: Tile) -> Result<(), String> {
        if !self.can_change_source() {
            return Err("Choose a location before pasting.".into());
        }
        let info = Room
            .info()
            .filter(|r| r.id == self.room)
            .ok_or("Room changed.")?;
        Area::between(tile, tile).validate(&info)?;
        self.coords = [tile.x.to_string(), tile.y.to_string()];
        if self.in_preview() {
            self.pick(Picking::Origin);
            self.choose_at(&Target::Tile(tile), tile)
        } else {
            self.requested = Some(tile);
            Ok(())
        }
    }

    pub fn draw(&mut self, over: &mut Overlay) {
        if !self.in_preview() || (self.anchor.is_none() && self.picker == Picking::None) {
            return;
        }
        if let Some(origin) = self.preview_origin() {
            let area = self.area(origin);
            let heights = !self.flat_ghosts && preview::use_ghosts(&self.preset.furni);
            let start = format!("Start ({}, {})", origin.x, origin.y);
            if heights {
                // Leave the furniture unobstructed unless labels are requested.
                area.draw_with_limit(over, 0);
                over.corner(Corner::TopLeft)
                    .text(start)
                    .background(Color::rgb(20, 83, 103));
                if self.show_heights
                    && let Some(base) = self.ghosts.base(origin)
                {
                    crate::markers::draw(over, &self.preset.furni, origin, base);
                }
            } else {
                area.draw(over);
                over.tile(origin)
                    .text(start)
                    .background(Color::rgb(20, 83, 103))
                    .moved(0, -14);
            }
            if !heights
                && self.cart.anchors.len() <= 80
                && self.picker != Picking::Helper
                && self.parking.is_none()
            {
                for tile in &self.cart.anchors {
                    over.tile((tile.x + origin.x, tile.y + origin.y))
                        .paint(Color::rgb(76, 240, 177))
                        .opacity(53);
                }
            }
        }
        let hint = match self.picker {
            Picking::Origin => "Click where to paste. Esc cancels.",
            Picking::Helper => "Click your stack tile outside the layout",
            Picking::Area => "Click an empty spot for the triggers.",
            Picking::Spare => "Select where to drop the stack tile.",
            Picking::None => "Check the preview. Esc clears it.",
        };
        over.corner(Corner::TopLeft)
            .text(hint)
            .background(Color::rgb(18, 53, 70));
        let trigger = if self.picker == Picking::Area {
            preview::under_pointer()
        } else {
            self.staging.as_ref().and_then(Staging::anchor)
        };
        if let Some(t) = trigger {
            let blocked = self.reserved(t)
                || (!self.options.drop_spare && self.parking_area().is_some_and(|a| a.contains(t)));
            let color = if blocked {
                Color::rgb(235, 78, 71)
            } else {
                Color::rgb(195, 133, 255)
            };
            if self.picker != Picking::Area
                && let Some(stage) = &self.staging
            {
                for &slot in stage.tiles.iter().skip(1).take(120) {
                    over.tile(slot).paint(color).opacity(56);
                }
            }
            over.tile(t).paint(color).opacity(70);
            over.tile(t)
                .text(if self.recipe.trigger_count > 0 {
                    "Triggers"
                } else {
                    "stack tile"
                })
                .background(Color::rgb(87, 49, 126))
                .moved(0, -14);
        }
        let parking = if matches!(self.picker, Picking::Spare | Picking::Helper) {
            preview::under_pointer()
        } else {
            self.parking
        };
        if let Some(t) = parking
            && let Some(code) = self.options.stack
            && let Some((mut width, mut length)) = placement::stack_size(code)
        {
            let selected = if self.picker == Picking::Helper {
                Furniture.under_pointer()
            } else {
                self.helper.clone()
            };
            if !self.options.drop_spare
                && selected
                    .is_some_and(|f| matches!(f.direction, Direction::East | Direction::West))
            {
                std::mem::swap(&mut width, &mut length);
            }
            for x in t.x..t.x + width {
                for y in t.y..t.y + length {
                    let inside = self.reserved((x, y).into())
                        || (self.recipe.trigger_count > 0 && trigger == Some((x, y).into()));
                    let color = if inside {
                        Color::rgb(235, 78, 71)
                    } else {
                        Color::rgb(250, 188, 58)
                    };
                    over.tile((x, y)).paint(color).opacity(56);
                }
            }
            over.tile(t)
                .text(format!("{} stack tile", self.options.stack_label()))
                .background(Color::rgb(143, 94, 12));
        }
    }

    fn parking_area(&self) -> Option<Area> {
        let t = self.parking?;
        let (mut w, mut h) = placement::stack_size(self.options.stack?)?;
        if self
            .helper
            .as_ref()
            .is_some_and(|f| matches!(f.direction, Direction::East | Direction::West))
        {
            std::mem::swap(&mut w, &mut h);
        }
        Some(Area::between(t, (t.x + w - 1, t.y + h - 1).into()))
    }

    fn reserved(&self, t: Tile) -> bool {
        self.anchor.is_some_and(|a| {
            self.area(a).contains(t)
                || self
                    .recipe
                    .snapshot_tiles
                    .binary_search(&Tile {
                        x: t.x - a.x,
                        y: t.y - a.y,
                    })
                    .is_ok()
        })
    }

    fn find_space(&self, info: &RoomInfo, at: Tile) -> Result<crate::space::Space, String> {
        self.anchor.ok_or("Choose the layout location first.")?;
        let existing = if self.options.drop_spare {
            None
        } else {
            self.parking_area()
        };
        crate::space::Space::find(info, at, self.recipe.trigger_count, self.options, |t| {
            Some(t) == info.door || self.reserved(t) || existing.is_some_and(|a| a.contains(t))
        })
    }

    fn trigger_space(&self, info: &RoomInfo, at: Tile) -> Result<Option<Staging>, String> {
        let existing = if self.options.drop_spare {
            None
        } else {
            self.parking_area()
        };
        let options = Options {
            drop_spare: false,
            ..self.options
        };
        crate::space::Space::find(info, at, self.recipe.trigger_count, options, |t| {
            Some(t) == info.door || self.reserved(t) || existing.is_some_and(|a| a.contains(t))
        })
        .map(|space| space.staging)
    }

    // A normal paste never needs an extra click for the temporary tile.
    // Triggers get first choice of space. Keep them reserved during fallback.
    fn auto_spare(&mut self, info: &RoomInfo, near: Tile) {
        let Some(code) = self.options.spare() else {
            return;
        };
        self.parking = crate::space::Space::spare(info, near, code, |t| {
            self.reserved(t) || self.staging.as_ref().is_some_and(|s| s.contains(t))
        });
        if self.parking.is_none() {
            self.pick(Picking::Spare);
            self.message = "Couldn't find a clear spot for the stack tile.".into();
        }
    }

    fn check_spare(&self, info: &RoomInfo, at: Tile) -> Result<(), String> {
        crate::space::Space::find(info, at, 0, self.options, |t| {
            Some(t) == info.door || self.reserved(t) || self.staging.as_ref().is_some_and(|s| s.contains(t))
        }).map(|_| ()).map_err(|_| format!(
            "That spot is blocked. Choose a clear, level {} space outside the layout and triggers.",
            self.options.stack_label()
        ))
    }

    fn validate_space(&mut self, info: &RoomInfo) -> Result<(), String> {
        if self.recipe.trigger_count > 0 {
            let at = self
                .staging
                .as_ref()
                .and_then(Staging::anchor)
                .ok_or("Choose a spot for the triggers.")?;
            let fresh = self.trigger_space(info, at)?;
            if fresh.as_ref().map(|s| (&s.tiles, s.height))
                != self.staging.as_ref().map(|s| (&s.tiles, s.height))
            {
                return Err("The trigger area changed. Choose it again.".into());
            }
        }
        if self.options.drop_spare {
            let spot = self.parking.ok_or("Select where to drop the stack tile.")?;
            if let Err(message) = self.check_spare(info, spot) {
                self.parking = None;
                self.pick(Picking::Spare);
                return Err(message);
            }
        }
        Ok(())
    }

    pub fn choose(&mut self, target: &Target, under: Option<Tile>) -> bool {
        if matches!(target, Target::Window | Target::Wall) {
            return false;
        }
        let at = match target {
            Target::Tile(t) => Some(*t),
            Target::Furni(f) => f.tile,
            _ => under,
        };
        let Some(tile) = at else { return false };
        if self.picker == Picking::None {
            if self.stage == Stage::Check {
                return matches!(target, Target::Tile(_) | Target::Furni(_));
            }
            if self.stage != Stage::Ready
                || self.recipe.trigger_count != 0
                || self.helper.is_some()
                || !matches!(target, Target::Tile(_) | Target::Furni(_))
            {
                return false;
            }
            if self.anchor == Some(tile) {
                return true;
            }
            if let Err(why) = self.request_origin(tile) {
                self.message = why;
            }
            return true;
        }
        if let Err(why) = self.choose_at(target, tile) {
            self.message = why;
        }
        true
    }

    fn choose_at(&mut self, target: &Target, tile: Tile) -> Result<(), String> {
        let info = Room
            .info()
            .filter(|r| r.id == self.room)
            .ok_or("Room changed.")?;
        if self.picker == Picking::Origin {
            self.area(tile).validate(&info)?;
            self.coords = [tile.x.to_string(), tile.y.to_string()];
            if self.ghosts.at() != Some(tile) {
                self.clear_ghosts();
            }
            self.anchor = Some(tile);
            self.checked = 0;
            self.base = f32::INFINITY;
            self.stage = Stage::Check;
        } else if self.picker == Picking::Spare {
            self.check_spare(&info, tile)?;
            self.parking = Some(tile);
        } else if self.picker == Picking::Area {
            // Prefer a single click. If only the triggers fit, keep their spot
            // and let the next click pick any clear footprint for the helper.
            match self.find_space(&info, tile) {
                Ok(space) => {
                    self.staging = space.staging;
                    if self.options.drop_spare {
                        self.parking = space.spare;
                    }
                }
                Err(_) if self.options.drop_spare => {
                    self.staging = self.trigger_space(&info, tile)?;
                    self.auto_spare(&info, tile);
                    if self.parking.is_none() {
                        return Ok(());
                    }
                }
                Err(why) => return Err(why),
            }
        } else {
            let code = self
                .options
                .stack
                .ok_or("Choose a stack tile size first.")?;
            let f = target
                .furni()
                .filter(|f| f.class.code == code && placement::is_helper(f))
                .ok_or_else(|| format!("Choose a {} stack tile.", self.options.stack_label()))?;
            if self.preset.references_outside(f.id.number) {
                return Err("That stack tile is linked by an outside WIRED selection. Choose a different one.".into());
            }
            placement::Helper::new(f)?;
            let (mut width, mut height) =
                placement::stack_size(code).ok_or("Unknown stack tile size.")?;
            if matches!(f.direction, Direction::East | Direction::West) {
                std::mem::swap(&mut width, &mut height);
            }
            Area::between(tile, (tile.x + width - 1, tile.y + height - 1).into())
                .validate(&info)?;
            self.anchor.ok_or("Select a location first.")?;
            for x in tile.x..tile.x + width {
                for y in tile.y..tile.y + height {
                    let t = Tile { x, y };
                    if self.reserved(t) || self.staging.as_ref().is_some_and(|s| s.contains(t)) {
                        return Err(
                            "Keep the stack tile outside the layout, snapshots and trigger area."
                                .into(),
                        );
                    }
                }
            }
            self.helper = Some(f.clone());
            self.parking = Some(tile);
        }
        self.expires = Clock.open_for() + Duration::from_secs(120);
        self.message.clear();
        self.picker = Picking::None;
        if self.stage == Stage::Ready
            && !self.options.drop_spare
            && self.options.stack.is_some()
            && self.helper.is_none()
        {
            self.pick(Picking::Helper);
        }
        Ok(())
    }

    fn check(&mut self) -> Result<(), String> {
        let origin = self.anchor.ok_or("Choose a starting tile.")?;
        let width = self.cart.width;
        let floor_size = width * self.cart.height;
        let size = floor_size + self.recipe.snapshot_tiles.len() as i32;
        for _ in 0..512 {
            if self.checked >= size {
                break;
            }
            if self.checked >= floor_size {
                let rel = self.recipe.snapshot_tiles[(self.checked - floor_size) as usize];
                let t = Tile {
                    x: origin.x.saturating_add(rel.x),
                    y: origin.y.saturating_add(rel.y),
                };
                let info = Room.info().ok_or("Room changed.")?;
                if t.x < 0
                    || t.y < 0
                    || t.x >= info.width
                    || t.y >= info.length
                    || Room
                        .floor_height(t)
                        .is_none_or(|h| !h.is_finite() || h < 0.0)
                {
                    return Err(format!(
                        "Snapshot position ({}, {}) needs floor. Choose another location.",
                        t.x, t.y
                    ));
                }
                self.checked += 1;
                continue;
            }
            if let Some(h) = preview::floor_at(&self.cart, origin, self.checked)? {
                self.base = self.base.min(h)
            }
            self.checked += 1;
        }
        if self.checked == size {
            if !self.base.is_finite() {
                return Err("The floor plan is unavailable.".into());
            }
            self.stage = Stage::Ready;
            if self.recipe.trigger_count > 0 {
                self.pick(Picking::Area);
            } else if self.options.drop_spare {
                let info = Room.info().ok_or("Room changed.")?;
                self.auto_spare(&info, origin);
            } else if self.options.stack.is_some() {
                self.pick(Picking::Helper);
            }
        }
        Ok(())
    }

    pub fn added(&mut self, f: &Furni) {
        if let Some(drop) = &mut self.dropping {
            drop.added(f)
        }
        if let Some(run) = &mut self.run {
            run.added(f)
        }
    }
    pub fn moved(&mut self, f: &Furni) {
        if let Some(run) = &mut self.run {
            run.moved(f);
        }
    }
    pub fn gone(&mut self, f: &OwnedFurni) {
        if let Some(drop) = &mut self.dropping {
            drop.gone(f)
        }
        if let Some(run) = &mut self.run {
            run.gone(f)
        }
    }
    pub fn removed(&mut self, f: &Furni) {
        if let Some(run) = &mut self.run {
            run.removed(f)
        }
        if self.picking_up.is_some_and(|(id, _)| id == f.id) {
            self.picking_up = None
        }
    }
    pub fn receive(&mut self, p: &PacketIn) {
        if let Some(run) = &mut self.run {
            run.receive(p)
        }
    }

    fn begin(&mut self, club: &mut Club) -> Result<(), String> {
        let info = Room
            .info()
            .filter(|r| r.id == self.room && allowed(r))
            .ok_or("Room or editing rights changed.")?;
        let origin = self.anchor.ok_or("Select a location first.")?;
        self.preset.check_outside()?;
        self.recipe.check_existing_triggers(origin)?;
        self.validate_space(&info)?;
        if self.recipe.needs_support && self.options.stack.is_none() {
            return Err(
                "Choose a stack tile in Settings to preserve the space for parked triggers.".into(),
            );
        }
        if self.options.stack.is_some() && !self.options.drop_spare && self.helper.is_none() {
            return Err("Select your stack tile first.".into());
        }
        self.clear_ghosts();
        if self.cart.club_count > 0 && club.remaining().is_some_and(|n| n < self.cart.club_count) {
            self.cart.missing = vec!["Builders' Club capacity changed. Check again.".into()];
            self.stage = Stage::Missing;
            return Ok(());
        }
        self.message.clear();
        self.picker = Picking::None;
        if let Some(code) = self.options.spare() {
            let spot = self.parking.ok_or("Select where to drop the stack tile.")?;

            let spare = self
                .cart
                .spare
                .as_ref()
                .ok_or("The extra tile is unavailable.")?;
            let z = Room
                .floor_height(spot)
                .ok_or("No floor at the parking location.")?;
            self.dropping = Some(spare.start(&supply::helper_item(code)?, spot, z, None)?);
            self.stage = Stage::Drop;
        } else {
            if let Some(f) = &self.helper
                && Furniture.with_id(f.id).as_ref() != Some(f)
            {
                return Err("The stack tile moved. Select it again.".into());
            }
            self.start_run(origin);
        }
        if self.cart.club_count > 0 {
            let temporary = matches!(self.cart.spare, Some(supply::Supply::Club(_)));
            self.estimated_usage = club.start_loans(self.cart.club_count - usize::from(temporary));
        }
        Ok(())
    }

    fn start_run(&mut self, origin: Tile) {
        let mut run = Run::new(origin, self.base, self.helper.clone(), self.staging.take());
        if let Some(part) = self.partial.as_ref() {
            // Same trigger isolation as a recoverable error skipped mid-paste.
            run.skipped = part.items + part.settings;
        }
        self.run = Some(run);
        self.stage = Stage::Run;
    }

    fn finish(&mut self, stop: bool) {
        self.finished = !stop;
        if stop && let Some(run) = self.run.as_mut() {
            run.stopping = true;
        }
        let summary = self.run.as_ref().map_or_else(String::new, |r| r.summary());
        let action = if stop {
            "Paste stopped"
        } else if self.run.as_ref().is_some_and(|run| run.skipped > 0) {
            "Pasted with skips"
        } else {
            "Paste complete"
        };
        self.message = format!("{action}. {summary}.");
        if self.options.drop_spare
            && let Some(f) = &self.helper
        {
            // Never pick up an unrelated room tile or a user's existing helper.
            if let Some(current) = Furniture.with_id(f.id)
                && current.class.code == f.class.code
                && current.owner_id == f.owner_id
            {
                Furniture.pick_up(f.id);
                self.picking_up = Some((f.id, Clock.open_for() + Duration::from_secs(8)));
                self.stage = Stage::Return;
                return;
            }
        }
        self.end()
    }
    fn end(&mut self) {
        self.clear_ghosts();
        self.stage = Stage::End;
        Chat.notice(&self.message);
    }
    pub fn tick(&mut self, club: &mut Club, style: Style) {
        if self.stage == Stage::End {
            return;
        }
        let Some(info) = Room.info().filter(|r| r.id == self.room && allowed(r)) else {
            self.finished = false;
            club.cancel();
            self.message="Room or editing rights changed. Paste stopped. Check any placed items and stack tile.".into();
            self.end();
            return;
        };
        if self.in_preview() {
            if Clock.open_for() >= self.expires && self.escape() {
                self.message =
                    "Preview expired. Pick a location or apply the coordinates again.".into();
            }
            self.update_ghosts(&info, style);
        }
        if let Err(why) = self.step(club) {
            match self.stage {
                Stage::Check => {
                    self.pick(Picking::Origin);
                    self.message = why;
                }
                Stage::Run => {
                    if let Some(run) = &mut self.run {
                        run.paused = Some(why.clone());
                        if run.always_skip && run.skip(&self.preset, &self.recipe) {
                            return;
                        }
                    }
                    Chat.notice(format!("Paste paused. {why}"));
                }
                Stage::Drop => {
                    if self.dropping.as_ref().is_some_and(|t| !t.sent()) {
                        self.dropping = None;
                        self.parking = None;
                        self.stage = Stage::Ready;
                        self.pick(Picking::Spare);
                    }
                    self.message = why;
                }
                _ => {
                    club.cancel();
                    self.message = why;
                    self.end();
                }
            }
        } else if self.complete() {
            if self.cart.club_count > 0 {
                club.finished_loans(self.estimated_usage);
            }
            if self.repeat {
                crate::RoomPresets::PANEL.open();
                self.again(club);
            }
        }
    }

    fn destination_ui(&mut self, ui: &mut Ui, style: &mut Style) {
        if self.picker == Picking::Origin {
            ui.text("Click a tile or enter X and Y.")
                .bold()
                .color(Color::rgb(20, 88, 111));
        } else if let Some(at) = self.anchor {
            ui.text(format!("Starting tile ({}, {})", at.x, at.y))
                .bold();
            if self.stage == Stage::Ready
                && self.picker == Picking::None
                && self.staging.is_none()
                && self.helper.is_none()
            {
                ui.text("Click another tile to reposition.").small();
            }
        } else {
            ui.text("Starting tile").bold();
        }
        let mut edited = false;
        ui.row(|ui| {
            edited |= ui
                .input("X", &mut self.coords[0])
                .longest(6)
                .placeholder("0")
                .changed();
            edited |= ui
                .input("Y", &mut self.coords[1])
                .longest(6)
                .placeholder("0")
                .changed();
        });
        if edited {
            self.escape();
            self.message.clear();
        }
        let ghosts = preview::use_ghosts(&self.preset.furni);
        ui.row(|ui| {
            if ui.button("Preview here").clicked() {
                let result = preview::tile(&self.coords[0], &self.coords[1])
                    .and_then(|tile| self.request_origin(tile));
                if let Err(why) = result {
                    self.message = why;
                }
            }
            if self.picker != Picking::Origin {
                let action = if self.anchor.is_some() {
                    "Change location"
                } else {
                    "Pick location"
                };
                if ui.link(action).clicked() {
                    self.pick(Picking::Origin);
                }
            }
            if ghosts
                && ui
                    .link(if self.show_options {
                        "Hide options"
                    } else {
                        "Preview options"
                    })
                    .clicked()
            {
                self.show_options = !self.show_options;
            }
        });
        if ghosts {
            if self.show_options {
                if style.controls(ui) {
                    self.repaint(*style);
                }
                ui.row(|ui| {
                    ui.toggle("Flat preview", &mut self.flat_ghosts);
                    ui.enabled(!self.flat_ghosts && style.paint().is_some(), |ui| {
                        ui.toggle("Show heights", &mut self.show_heights);
                    });
                });
            }
            if self.flat_ghosts {
                ui.text("Flat preview uses the current stack height.")
                    .small();
            }
        } else {
            ui.text("Tile preview for large layouts. The outline shows the full area.")
                .small();
        }
        if self.stage == Stage::Check {
            ui.text("Checking floor…").small();
        }
    }

    // True means back to the save list. Closing the window alone never aborts
    // a job which the player has already confirmed.
    pub fn view(
        &mut self,
        ui: &mut Ui,
        club: &mut Club,
        source: &mut String,
        style: &mut Style,
        settings: &mut bool,
    ) -> bool {
        ui.title(match self.stage {
            Stage::Preview | Stage::Check | Stage::Ready => "Paste preview",
            Stage::Drop | Stage::Run | Stage::Return => "Pasting",
            Stage::End => "Paste summary",
            Stage::Missing => "Paste",
            Stage::Inventory | Stage::Stock | Stage::Allocate if self.reusing => "Paste preview",
            _ => "Checking furniture",
        });
        if self.can_change_source() {
            Source::picker(ui, source);
            self.sync_options(
                Options {
                    source: Source::parse(source),
                    ..self.selected_options()
                },
                club,
            );
        }
        if !self.in_preview() {
            ui.text(&self.file).small();
        }
        match self.stage {
            Stage::Reading => {
                ui.progress("Reading JSON", self.reader.as_ref().unwrap().fraction());
            }
            Stage::Partial | Stage::Plan | Stage::Prepare | Stage::Validate => {
                ui.text("Checking placements and WIRED links…");
            }
            Stage::Inventory | Stage::Stock | Stage::Allocate if self.reusing => {
                ui.text(if self.inventory_wait.is_some() {
                    "Waiting for inventory to load…"
                } else {
                    "Preparing the preview…"
                });
            }
            Stage::Inventory | Stage::Stock | Stage::Allocate => {
                ui.text(match self.options.source {
                    Source::Owned => "Checking inventory only…",
                    Source::Club => "Checking Builders' Club only…",
                    _ => "Checking furniture availability…",
                });
            }
            Stage::Club => {
                ui.text(&self.club_status);
            }
            Stage::Missing => {
                if self.options.source == Source::Owned {
                    ui.text("Using inventory only.").small();
                } else if !self.club_status.is_empty() {
                    ui.text(&self.club_status).small();
                }
                if self.cart.capacity_shortage > 0 {
                    ui.text(format!(
                        "Builders' Club needs {} more free slots.",
                        self.cart.capacity_shortage
                    ))
                    .bold();
                } else if self.message.is_empty() {
                    ui.text("Missing furniture").bold();
                } else {
                    ui.text("Availability check incomplete").bold();
                }
                if !self.cart.missing.is_empty() {
                    ui.list((25 * self.cart.missing.len() as u32).clamp(26, 118), |ui| {
                        for missing in self.cart.missing.iter().take(100) {
                            ui.text(missing);
                        }
                        if self.cart.missing.len() > 100 {
                            ui.text(format!(
                                "And {} other classes.",
                                self.cart.missing.len() - 100
                            ));
                        }
                    });
                }
                if self.cart.spare_missing {
                    ui.text("No spare? Choose another option just for this paste.")
                        .small();
                    ui.row(|ui| {
                        if ui.button("Use room tile").clicked() {
                            self.options.drop_spare = false;
                            self.refresh(club);
                        }
                        if !self.recipe.needs_support && ui.button("No tile this time").clicked() {
                            self.options.drop_spare = false;
                            self.options.stack = None;
                            self.refresh(club);
                        }
                    });
                } else {
                    ui.text("Change the furniture source above or check Paste settings.")
                        .small();
                }
                let shortage = !self.cart.unavailable.is_empty() || self.cart.spare_missing;
                let available = self.preset.furni.len() - self.cart.unavailable.len();
                if shortage {
                    if available == 0 {
                        ui.text("No items are available to paste.").bold();
                    } else if self.cart.unavailable.is_empty() {
                        ui.text("All items are available except the spare.").small();
                    } else {
                        ui.text(format!(
                            "Preview {available} of {} items before you paste.",
                            self.preset.furni.len()
                        ))
                        .small();
                    }
                }
                ui.row(|ui| {
                    if shortage {
                        ui.enabled(available > 0, |ui| {
                            if ui.button("Paste the preset anyway").clicked() && available > 0 {
                                self.stage = Stage::Partial;
                            }
                        });
                    }
                    if ui.button("Check again").clicked() {
                        self.refresh(club);
                    }
                });
            }
            Stage::Preview | Stage::Check | Stage::Ready => {
                let area = match (self.cart.width, self.cart.height) {
                    (1, 1) => "1 tile".to_owned(),
                    (w, h) => format!("{w} × {h} tiles"),
                };
                let contents = crate::contents(self.cart.items.len(), self.recipe.saves);
                ui.text(format!("{area}, {contents}")).bold();
                let note = self.partial_note();
                if !note.is_empty() {
                    ui.text(&note).bold();
                }
                let mut summary = format!("{} from inventory", self.cart.own_count);
                if self.cart.club_count > 0 {
                    summary.push_str(&format!(", {} from BC", self.cart.club_count));
                }
                if self.options.drop_spare {
                    summary.push_str(" (includes stack tile)");
                }
                ui.text(summary).small();
                if self.cart.club_count > 0 && club.remaining().is_none() {
                    ui.text("BC will check your allowance as you paste.")
                        .small();
                }
                if self.preset.outside_count() > 0 {
                    ui.text(format!(
                        "Keeping {} in this room.",
                        crate::count(self.preset.outside_count(), "outside link")
                    ))
                    .small();
                }
                if self.recipe.first_count > 0 {
                    ui.text(format!(
                        "First, set up {} and any add-ons.",
                        crate::count(self.recipe.variable_count, "variable")
                    ))
                    .small();
                }
                ui.separator();
                self.destination_ui(ui, style);
                if self.stage == Stage::Ready {
                    if self.options.stack.is_some() && !self.options.drop_spare {
                        if self.picker == Picking::Helper {
                            ui.text("Select stack tile").bold();
                            ui.text(format!(
                                "Click your {} tile outside the layout.",
                                self.options.stack_label()
                            ))
                            .small();
                        } else if self.picker != Picking::Area {
                            ui.row(|ui| {
                                if ui.button("Select stack tile").clicked() {
                                    self.pick(Picking::Helper)
                                }
                                if let Some(t) = self.parking {
                                    ui.text(format!("Returns to ({}, {})", t.x, t.y)).small();
                                } else {
                                    ui.text(self.options.stack_label()).small();
                                }
                            });
                        }
                    } else if self.recipe.needs_support && self.options.stack.is_none() {
                        ui.text("Choose a stack tile in Paste settings to fit triggers under furniture.").bold();
                    }
                    if self.recipe.trigger_count > 0 || self.options.drop_spare {
                        ui.separator();
                        let count = self.recipe.trigger_count;
                        if let Some(stage) = &self.staging
                            && let Some(t) = stage.anchor()
                        {
                            ui.text(format!(
                                "Triggers at ({}, {}), height {:.2}",
                                t.x, t.y, stage.height
                            ))
                            .small();
                        }
                        if self.options.drop_spare
                            && let Some(t) = self.parking
                        {
                            ui.text(format!("Stack tile at ({}, {})", t.x, t.y)).small();
                        }
                        if self.picker == Picking::Spare {
                            ui.text("Select where to drop the stack tile.").bold();
                            ui.text(format!(
                                "Click a clear, level {} space.",
                                self.options.stack_label()
                            ))
                            .small();
                        } else if self.picker == Picking::Area {
                            ui.text("Click an empty spot for the triggers.")
                                .bold()
                                .color(Color::rgb(20, 88, 111));
                            if count > 1 && self.options.stack.is_none() {
                                ui.text(format!(
                                    "Choose {count} connected squares at the same height."
                                ))
                                .small();
                            }
                        } else if self.picker == Picking::None
                            && count > 0
                            && ui.link("Move trigger area").clicked()
                        {
                            self.pick(Picking::Area)
                        }
                    }
                    if self.picker == Picking::None
                        && (self.options.stack.is_none() || self.parking.is_some())
                        && (!self.recipe.needs_support || self.options.stack.is_some())
                        && (self.recipe.trigger_count == 0 || self.staging.is_some())
                    {
                        if self.recipe.saves > 0 {
                            ui.text("Close open WIRED editors before pasting.").small();
                        }
                        ui.row(|ui| {
                            if ui.button("Paste here").clicked()
                                && let Err(why) = self.begin(club)
                            {
                                self.message = why;
                            }
                            ui.toggle("Repeat paste", &mut self.repeat)
                                .tip("Open a new preview after each successful paste. You still choose each destination.");
                        });
                    }
                }
            }
            Stage::Drop => {
                ui.text("Placing the temporary stack tile...");
                if !self.message.is_empty() && ui.button("Retry").clicked() {
                    self.message.clear();
                    self.dropping.as_mut().unwrap().retry();
                }
                if ui.button("Stop pasting").clicked() {
                    self.dropping.as_mut().unwrap().cancel();
                    self.message =
                        "Paste stopped. Check the temporary tile at the parking location.".into();
                    self.end();
                }
            }
            Stage::Run => {
                let run = self.run.as_mut().unwrap();
                ui.progress(run.summary(), run.progress(&self.recipe));
                ui.text(run.status(&self.recipe, &self.preset));
                if !run.stopping || run.paused.is_some() {
                    let can_skip = run.can_skip();
                    if self.recipe.trigger_count > 0
                        && (can_skip || run.always_skip || run.skipped > 0)
                    {
                        ui.text("Skipping a step leaves triggers parked for review.")
                            .small();
                    }
                    match errors::controls(
                        ui,
                        run.paused.as_deref(),
                        &mut run.always_skip,
                        !run.lost_item,
                        can_skip,
                    ) {
                        errors::Action::Retry => run.retry(),
                        errors::Action::Skip => {
                            run.skip(&self.preset, &self.recipe);
                        }
                        errors::Action::Wait => {}
                    }
                }
                if ui
                    .button(if run.stopping {
                        "Stop immediately"
                    } else {
                        "Stop pasting"
                    })
                    .clicked()
                    && run.cancel()
                {
                    self.finish(true);
                }
            }
            Stage::Return => {
                ui.text("Returning the temporary stack tile…");
            }
            Stage::End => {
                if self.complete()
                    && ui
                        .button("Paste again")
                        .tip("Preview this layout at another location")
                        .clicked()
                {
                    self.again(club);
                    return false;
                }
            }
        }
        if !self.message.is_empty() {
            ui.text(&self.message);
        }
        let mut back = false;
        if !self.placing() {
            ui.row(|ui| {
                back = ui.link("Back").clicked();
                if self.can_change_source() && ui.link("Paste settings").clicked() {
                    *settings = true;
                }
            });
        }
        if back {
            self.clear_ghosts();
            club.cancel();
        }
        back
    }

    fn step(&mut self, club: &mut Club) -> Result<(), String> {
        match self.stage {
            Stage::Reading => {
                let r = self.reader.as_mut().unwrap();
                if r.batch()? {
                    self.preset = std::mem::take(&mut r.preset);
                    if !self.keep_links {
                        self.preset.forget_outside();
                    }
                    self.stage = Stage::Plan;
                }
            }
            Stage::Partial => self.prepare_partial()?,
            Stage::Plan => {
                self.plan = Some(plan::build(&self.preset)?);
                self.stage = Stage::Prepare;
            }
            Stage::Prepare => {
                self.recipe = Recipe::new(&mut self.preset, self.plan.take().unwrap())?;
                self.stage = Stage::Validate;
            }
            Stage::Validate => {
                self.preset.check_outside()?;
                self.recipe.validate_writes(&self.preset)?;
                if let Some(part) = &self.partial {
                    if part.no_spare {
                        self.options.drop_spare = false;
                        if !self.recipe.needs_support {
                            self.options.stack = None;
                        }
                    }
                    self.stock.needed = Stock::count(&self.preset, self.options).needed;
                    self.stage = Stage::Allocate;
                } else {
                    self.validated = self.reader.take().map(Reader::into_bytes);
                    self.refresh(club);
                }
            }
            Stage::Inventory => {
                if self.options.source == Source::Club {
                    self.inventory.clear();
                } else if Inventory.is_loaded(Belongings::Furni) {
                    self.inventory = Inventory.furni();
                } else {
                    let now = Clock.open_for();
                    let since = *self.inventory_wait.get_or_insert(now);
                    if now.saturating_sub(since) >= Duration::from_secs(30) {
                        self.cart.missing =
                            vec!["Inventory did not load. Open your inventory and refresh.".into()];
                        self.stage = Stage::Missing;
                    }
                    return Ok(());
                }
                self.stage = Stage::Stock;
            }
            Stage::Stock => {
                self.stock.add(std::mem::take(&mut self.inventory));
                if self.options.source == Source::Owned {
                    self.stage = Stage::Allocate;
                    return Ok(());
                }
                let wanted = self.stock.wanted(self.options.source);
                if wanted.is_empty() || (self.reusing && club.reuse(&wanted)) {
                    self.stage = Stage::Allocate
                } else {
                    club.begin(wanted);
                    self.stage = Stage::Club;
                }
            }
            Stage::Club => match club.step(Clock.open_for()) {
                Ok(true) => {
                    self.club_status = club.status();
                    self.stage = Stage::Allocate;
                }
                Ok(false) => self.club_status = club.status(),
                Err(why) if self.options.source != Source::Club => {
                    club.cancel();
                    self.club_status.clear();
                    self.message = format!("{why} Checking inventory only.");
                    self.stage = Stage::Allocate;
                }
                Err(why) => {
                    club.cancel();
                    self.club_status.clear();
                    self.message = why;
                    self.stage = Stage::Missing;
                }
            },
            Stage::Allocate => {
                self.reusing = false;
                self.cart = self.stock.allocate(&self.preset, self.options, club)?;
                if self.cart.missing.is_empty() {
                    self.stock = Stock::default();
                    self.recipe
                        .reserve_snapshots(&self.preset, &self.cart.sizes);
                    if !self.message.is_empty() {
                        Chat.notice(&self.message);
                    }
                    self.pick(Picking::Origin);
                    if let Some(tile) = self.requested.take() {
                        if let Err(why) = self.request_origin(tile) {
                            self.message = why;
                        }
                    } else {
                        Chat.notice("Ready to paste. Click a tile or enter X and Y.");
                    }
                } else if self.partial.is_some() {
                    // The BC allowance changed during the partial check.
                    // Ask again using the complete save before dropping anything.
                    self.refresh(club);
                } else {
                    self.stage = Stage::Missing;
                }
            }
            Stage::Check => self.check()?,
            Stage::Drop if self.message.is_empty() => {
                // The room can change between the button click and the next tick.
                if !self.dropping.as_ref().unwrap().sent() {
                    let info = Room.info().ok_or("Room changed.")?;
                    self.check_spare(&info, self.parking.ok_or("Missing stack tile spot.")?)?;
                }
                if let Some(id) = self.dropping.as_mut().unwrap().step(Clock.open_for())? {
                    let f = Furniture
                        .with_id(id.into())
                        .ok_or("Cannot find the new stack tile.")?;
                    placement::Helper::new(&f)?;
                    self.preset.check_outside()?;
                    self.recipe.check_existing_triggers(self.anchor.unwrap())?;
                    if let Some(stage) = &mut self.staging {
                        stage.check(true)?;
                    }
                    self.helper = Some(f);
                    self.dropping = None;
                    self.start_run(self.anchor.unwrap());
                }
            }
            Stage::Run => {
                let run = self.run.as_mut().unwrap();
                if run.tick(&self.preset, &self.recipe, &self.cart.items)? {
                    let stopped = run.stopping;
                    self.finish(stopped)
                }
            }
            Stage::Return => {
                if let Some((id, limit)) = self.picking_up {
                    if Furniture.with_id(id).is_none() {
                        self.picking_up = None
                    } else if Clock.open_for() < limit {
                        return Ok(());
                    } else {
                        self.message
                            .push_str(&format!(" Check the spare stack tile (room ID {id})."));
                    }
                }
                self.end()
            }
            _ => {}
        }
        Ok(())
    }
}
