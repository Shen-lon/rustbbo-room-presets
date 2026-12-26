//! Personal, local move previews. Originals are only hidden while the preview
//! is active. The real furniture is touched exclusively by a confirmed Run.
mod axes;
mod classes;
mod inputs;
mod plan;
mod run;
mod terrain;
#[cfg(test)]
mod tests;
mod view;

use crate::{area::Area, placement};
use plan::{Offset, Plan};
use plugins::prelude::*;
use run::Run;
use std::collections::BTreeMap;
use terrain::Terrain;

type Selection = BTreeMap<FurniId, Furni>;
// Rustbbo allows 200 ghosts and 500 overlay marks. Reserve at most 100
// marks for the controls, then one per source and one per excess target.
const GHOSTS: usize = 200;
const LIMIT: usize = 300;
const CYAN: Color = Color::rgb(72, 215, 253);
const RED: Color = Color::rgb(243, 67, 62);

// At 0.01 steps the old and new stack heights must be distinguishable.
fn same_level(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.0051
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Idle,
    Items,
    Stack,
    Area(Option<Tile>),
    Adjust,
    Aim,
    Helper,
    Axis(usize, Tile, Offset),
}
impl Mode {
    fn preview(self) -> bool {
        matches!(
            self,
            Self::Adjust | Self::Aim | Self::Helper | Self::Axis(..)
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Quick {
    Item,
    Stack,
    Area,
}

#[derive(Default)]
pub(crate) struct Mover {
    quick: bool,
    room: Option<i32>,
    seen: Option<Duration>,
    mode: Mode,
    selected: Selection,
    candidates: Selection,
    classes: classes::Classes,
    offset: Offset,
    edits: [Option<(i32, String)>; 3],
    helper: Option<Furni>,
    plan: Plan,
    revision: u64,
    terrain: Terrain,
    ghosts: BTreeMap<FurniId, (GhostId, Ghost)>,
    paints: BTreeMap<FurniId, Paint>,
    dirty: bool,
    message: String,
    run: Option<Run>,
}

impl Mover {
    pub fn open(&mut self, quick: bool) {
        // Reopening the window must not lose a selection or an active preview.
        if self.running() || self.mode.preview() || !self.candidates.is_empty() {
            return;
        }
        if quick {
            self.quick(Quick::Item);
        } else if self.quick || self.mode == Mode::Idle {
            self.quick = false;
            self.mode = Mode::Items;
            self.message.clear();
            self.seen = Some(Clock.open_for());
        }
    }

    fn quick(&mut self, kind: Quick) {
        if self.running() {
            return;
        }
        self.reset();
        self.message.clear();
        self.quick = true;
        self.mode = match kind {
            Quick::Item => Mode::Items,
            Quick::Stack => Mode::Stack,
            Quick::Area => Mode::Area(None),
        };
        self.room = Room.info().filter(RoomInfo::can_build).map(|r| r.id);
        self.seen = Some(Clock.open_for());
    }

    fn aim(&mut self) {
        self.classes.pick = None;
        self.mode = Mode::Aim;
        self.rebuild();
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }
    pub fn capturing(&self) -> bool {
        self.mode != Mode::Idle && !self.running()
    }
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }
    pub fn heights(&mut self, p: &PacketIn) {
        if !p.is_cancelled() && self.terrain.receive(p) {
            self.invalidate();
        }
    }

    pub fn leave_room(&mut self) {
        self.clear_visuals();
        *self = Self::default();
    }
    pub fn leave_window(&mut self) {
        if !self.running() && self.seen.is_some() {
            self.reset();
            self.seen = None;
            self.message.clear();
        }
    }
    fn reset(&mut self) {
        self.quick = false;
        self.revision = self.revision.wrapping_add(1);
        self.clear_visuals();
        self.mode = Mode::Idle;
        self.selected.clear();
        self.candidates.clear();
        self.classes = Default::default();
        self.offset = Offset::default();
        self.edits = Default::default();
        self.helper = None;
        self.plan = Plan::default();
        self.dirty = false;
        self.room = None;
    }
    pub fn cancel(&mut self) {
        if let Some(run) = &mut self.run {
            run.stop = true;
        } else {
            self.reset();
            self.message = "Move cancelled. Nothing changed.".into();
        }
    }
    pub fn escape(&mut self) -> bool {
        if !self.capturing() && !self.running() {
            return false;
        }
        self.cancel();
        true
    }

    fn clear_visuals(&mut self) {
        for (_, (id, _)) in std::mem::take(&mut self.ghosts) {
            id.remove();
        }
        for (id, _) in std::mem::take(&mut self.paints) {
            Things::OneFurni(id).clean();
        }
    }

    fn paint(&mut self, id: FurniId, paint: Paint) {
        if self.paints.get(&id) == Some(&paint) {
            return;
        }
        let item = Things::OneFurni(id);
        if self.paints.insert(id, paint).is_some() {
            item.clean();
        }
        item.paint(&paint);
    }

    fn render(&mut self) {
        let mut desired = BTreeMap::new();
        for step in self.plan.moves.iter().take(GHOSTS) {
            let f = &self.selected[&step.id];
            desired.insert(
                f.id,
                f.class
                    .ghost(step.tile)
                    .direction(f.direction)
                    .state(f.state)
                    .height(step.height)
                    .opacity(78)
                    .outline(CYAN),
            );
        }
        self.ghosts.retain(|id, (handle, _)| {
            let keep = desired.contains_key(id);
            if !keep {
                handle.remove();
            }
            keep
        });
        let overflow: std::collections::BTreeSet<_> =
            self.plan.moves.iter().skip(GHOSTS).map(|s| s.id).collect();
        let ids: Vec<_> = self.selected.keys().copied().collect();
        for id in ids {
            let paint = if let Some(ghost) = desired.remove(&id) {
                if let Some((handle, previous)) = self.ghosts.get_mut(&id) {
                    if *previous != ghost {
                        handle.change(&ghost);
                        *previous = ghost;
                    }
                } else {
                    self.ghosts.insert(id, (ghost.show(), ghost));
                }
                Paint::new().hide()
            } else if overflow.contains(&id) {
                Paint::new().hide()
            } else if self.plan.blocked.contains_key(&id) {
                Paint::new()
                    .show()
                    .tint(Color::rgb(255, 100, 100))
                    .outline(RED)
            } else {
                Paint::new().show().outline(CYAN)
            };
            self.paint(id, paint);
        }
    }

    fn pivot(&self) -> Option<Tile> {
        self.selected
            .values()
            .filter_map(|f| f.tile)
            .min_by_key(|t| (t.x + t.y, t.x))
    }

    fn choose_helper(&mut self, f: &Furni) -> Result<(), String> {
        if self.selected.contains_key(&f.id) {
            return Err("Choose a stack tile outside the selection.".into());
        }
        placement::Helper::new(f)?;
        self.helper = Some(f.clone());
        self.revision = self.revision.wrapping_add(1);
        self.mode = Mode::Adjust;
        self.message.clear();
        self.dirty = true;
        Ok(())
    }

    fn auto_helper(&mut self) {
        if self.helper.is_some() {
            return;
        }
        let mut tiles: Vec<_> = Furniture
            .all()
            .into_iter()
            .filter(|f| placement::is_helper(f) && !self.selected.contains_key(&f.id))
            .collect();
        tiles.sort_by_key(|f| {
            let (w, h) = placement::stack_size(&f.class.code).unwrap();
            let too_small = self.selected.values().any(|item| {
                let (a, b) = placement::dimensions(&item.class, item.direction);
                (a > w || b > h) && (a > h || b > w)
            });
            (too_small, w * h, f.id)
        });
        self.helper = tiles
            .into_iter()
            .find(|f| placement::Helper::new(f).is_ok());
    }

    pub fn click(&mut self, target: &Target, under: Option<Tile>) -> bool {
        if !self.capturing() || matches!(target, Target::Window | Target::Nothing | Target::Wall) {
            return false;
        }
        if !self.mode.preview() && self.picking_class() {
            self.pick_class(target);
            return true;
        }
        let tile = match target {
            Target::Tile(t) => Some(*t),
            Target::Furni(f) => f.tile,
            _ => under,
        };
        let Some(t) = tile else { return false };
        let selecting = !self.mode.preview();
        match self.mode {
            Mode::Idle => return false,
            Mode::Items => {
                if let Target::Furni(f) = target {
                    self.group(vec![f.clone()]);
                } else if !self.selected.is_empty() && matches!(target, Target::Tile(_)) {
                    self.mode = Mode::Aim;
                    self.follow(t);
                    self.mode = Mode::Adjust;
                    self.rebuild();
                } else {
                    self.message = "Click an item, or choose Stack to select a tile.".into();
                }
            }
            Mode::Stack => self.group(
                Furniture
                    .all()
                    .into_iter()
                    .filter(|f| f.tile == Some(t))
                    .collect(),
            ),
            Mode::Area(None) => {
                self.mode = Mode::Area(Some(t));
                self.message.clear();
            }
            Mode::Area(Some(first)) => {
                let area = Area::between(first, t);
                self.group(
                    Furniture
                        .all()
                        .into_iter()
                        .filter(|f| f.tile.is_some_and(|p| area.contains(p)))
                        .collect(),
                );
                self.mode = Mode::Items;
            }
            Mode::Helper => {
                if let Some(f) = target.furni() {
                    if let Err(why) = self.choose_helper(f) {
                        self.message = why;
                    }
                } else {
                    self.message = "Click a stack tile already in the room.".into();
                }
            }
            Mode::Aim | Mode::Axis(..) => {
                self.follow(under.unwrap_or(t));
                self.mode = Mode::Adjust;
                self.rebuild();
            }
            Mode::Adjust => {
                self.edits = Default::default();
                let point = axes::floor_point(under.unwrap_or(t));
                if let Some(i) = self.axis_at(point) {
                    self.mode = Mode::Axis(i, point, self.offset);
                    self.message.clear();
                } else {
                    self.mode = Mode::Aim;
                    self.follow(t);
                    self.mode = Mode::Adjust;
                    self.rebuild();
                }
            }
        }
        if selecting && self.quick && !self.selected.is_empty() && !self.mode.preview() {
            self.aim();
        }
        true
    }

    fn follow(&mut self, t: Tile) {
        let old = self.offset;
        match self.mode {
            Mode::Aim => {
                if let Some(p) = self.pivot() {
                    self.offset.x = t.x - p.x;
                    self.offset.y = t.y - p.y;
                }
            }
            Mode::Axis(i, start, initial) => {
                let t = axes::floor_point(t);
                let (dx, dy) = (t.x - start.x, t.y - start.y);
                match i {
                    0 => self.offset.x = initial.x + dx,
                    1 => self.offset.y = initial.y + dy,
                    _ => self.offset.cm = (initial.cm - 50 * (dx + dy)).clamp(-8000, 8000),
                }
            }
            _ => {}
        }
        if old != self.offset {
            self.dirty = true;
        }
    }

    fn snapshot(&self) -> Result<Plan, String> {
        let info = Room
            .info()
            .filter(|r| Some(r.id) == self.room && r.can_build())
            .ok_or("Room or building rights changed.")?;
        let all = Furniture.all();
        let live: BTreeMap<_, _> = all.iter().map(|f| (f.id, f)).collect();
        if self
            .selected
            .iter()
            .any(|(id, f)| live.get(id).copied() != Some(f))
        {
            return Err("The selection changed. Select those items again.".into());
        }
        let helper = self.helper.as_ref().filter(|_| self.offset.stack);
        if helper.is_some_and(|f| live.get(&f.id).copied() != Some(f)) {
            return Err("The stack tile moved. Choose it again.".into());
        }
        plan::build(
            &self.selected,
            &all,
            self.offset,
            helper,
            &self.terrain,
            info.door,
        )
    }

    fn rebuild(&mut self) {
        self.dirty = false;
        match self.snapshot() {
            Err(why) => {
                self.clear_visuals();
                self.plan = Plan::default();
                self.message = why;
            }
            Ok(plan) => {
                if plan != self.plan {
                    self.revision = self.revision.wrapping_add(1);
                }
                self.plan = plan;
                self.message.clear();
                self.render();
            }
        }
    }

    fn apply(&mut self) {
        if self.plan.moves.is_empty() || self.mode != Mode::Adjust {
            return;
        }
        let Ok(current) = self.snapshot() else {
            self.rebuild();
            return;
        };
        if current != self.plan || self.dirty {
            self.rebuild();
            self.message = "The room changed. Review the new preview first.".into();
            return;
        }
        let helper = if self.offset.stack {
            let Some(h) = &self.helper else {
                self.message = "Select a stack tile first.".into();
                return;
            };
            Some(h)
        } else {
            None
        };
        match Run::new(current.moves.len(), helper) {
            Ok(run) => {
                self.clear_visuals();
                self.run = Some(run);
                self.message.clear();
            }
            Err(why) => self.message = why,
        }
    }

    pub fn tick(&mut self) {
        if self.running() {
            if Room
                .info()
                .is_none_or(|r| Some(r.id) != self.room || !r.can_build())
            {
                self.leave_room();
                Chat.notice("Move stopped. Room or building rights changed. Check the stack tile.");
                return;
            }
            if let Some(msg) =
                self.run
                    .as_mut()
                    .unwrap()
                    .tick(&self.selected, &self.plan.moves, &self.terrain)
            {
                self.run = None;
                self.reset();
                self.message = msg;
                Chat.notice(&self.message);
            }
            return;
        }
        if self
            .seen
            .is_some_and(|t| Clock.open_for().saturating_sub(t) > Duration::from_secs(2))
        {
            self.leave_window();
            return;
        }
        if self.mode.preview() {
            if matches!(self.mode, Mode::Aim | Mode::Axis(..))
                && let Some(t) = Pointer.tile()
            {
                self.follow(t);
            }
            if self.dirty {
                self.rebuild();
            }
        }
    }
}
