//! Single-flight room changes. Never send a later WIRED save until the
//! previous save is acknowledged and all temporary poses are restored.
use crate::{
    decode,
    placement::{self, Placement},
    plan::Plan,
    pose::Pose,
    preset::{Kind, Location, Preset, Row},
    save,
    staging::Staging,
    supply::Supply,
};
use plugins::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

mod partial;

pub(crate) type Ids = BTreeMap<i32, i32>;
type Variables = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy)]
enum Op {
    Place(usize),
    Save(Kind, usize),
    Refresh,
    Release(usize),
}

#[derive(Default)]
pub(crate) struct Recipe {
    steps: Vec<Op>,
    members: BTreeMap<i32, usize>,
    bindings: BTreeMap<i32, Vec<Value>>,
    pub snapshot_tiles: Vec<Tile>,
    setup_tiles: BTreeSet<Tile>,
    names: Variables,
    pub saves: usize,
    pub trigger_count: usize,
    pub needs_support: bool,
}

impl Recipe {
    pub fn new(p: &mut Preset, plan: Plan) -> Result<Self, String> {
        let mut r = Recipe {
            saves: plan.first_saves.len() + plan.last_saves.len(),
            trigger_count: plan.triggers.len(),
            needs_support: plan.needs_support,
            ..Default::default()
        };
        for (i, f) in p.furni.iter().enumerate() {
            r.members.insert(f.id, i);
            if !f.is_trigger() && Kind::from_code(&f.class_name).is_some() {
                r.setup_tiles.insert((f.location.x, f.location.y).into());
            }
        }
        for binding in std::mem::take(&mut p.bindings) {
            let id = binding["wiredId"]
                .as_i64()
                .ok_or("Missing binding WIRED ID.")? as i32;
            r.bindings.entry(id).or_default().push(binding);
        }
        // variables_map maps a local name to the *old* ID. A reference's
        // variableId can be a different, remote ID and must never replace it.
        for (name, old) in &p.wired.variables_map {
            r.names.insert(old.clone(), name.clone());
        }
        for row in &p.wired.variables {
            if !p.wired.variables_map.contains_key(&row.config)
                && p.furni[r.members[&row.wired_id]].class_name != "wf_var_reference"
                && let Some(old) = row
                    .variable_id
                    .as_ref()
                    .filter(|v| !matches!(v.as_str(), "" | "0" | "n"))
            {
                r.names
                    .entry(old.clone())
                    .or_insert_with(|| row.config.clone());
            }
        }
        let need_map = !p.wired.variables.is_empty()
            || plan
                .first_saves
                .iter()
                .chain(&plan.last_saves)
                .any(|&(k, i)| {
                    p.wired.rows(k)[i]
                        .variable_ids
                        .iter()
                        .any(|id| save::remap_variable(id, &Variables::new()).is_err())
                });
        // For a partial export that references variables in another stack,
        // resolve their names before placing anything.
        if need_map && p.wired.variables.is_empty() {
            r.steps.push(Op::Refresh)
        }
        r.steps.extend(plan.early.into_iter().map(Op::Place));
        let (definitions, modifiers): (Vec<_>, Vec<_>) = plan
            .first_saves
            .into_iter()
            .partition(|(k, _)| *k == Kind::Variable);
        r.steps
            .extend(definitions.into_iter().map(|(k, i)| Op::Save(k, i)));
        if !p.wired.variables.is_empty() {
            r.steps.push(Op::Refresh)
        }
        r.steps
            .extend(modifiers.into_iter().map(|(k, i)| Op::Save(k, i)));
        r.steps.extend(plan.later.into_iter().map(Op::Place));
        r.steps
            .extend(plan.last_saves.into_iter().map(|(k, i)| Op::Save(k, i)));
        r.steps.extend(plan.triggers.into_iter().map(Op::Release));
        Ok(r)
    }

    // The full rotated footprint can reach outside the layout, even when
    // the anchor stays inside. Keep both parking areas out of its way.
    pub fn reserve_snapshots(&mut self, p: &Preset, sizes: &[(i32, i32)]) {
        let mut tiles = BTreeSet::new();
        for b in self.bindings.values().flatten() {
            let i = self.members[&(b["furniId"].as_i64().unwrap() as i32)];
            let item = &p.furni[i];
            let (mut w, mut h) = sizes[i];
            let rotation = b["rotation"].as_i64().map_or(item.rotation, |v| v as u8);
            if matches!(rotation % 4, 1 | 2) {
                std::mem::swap(&mut w, &mut h);
            }
            let x = b["location"]["x"]
                .as_i64()
                .map_or(item.location.x, |v| v as i32);
            let y = b["location"]["y"]
                .as_i64()
                .map_or(item.location.y, |v| v as i32);
            if Kind::from_code(&item.class_name).is_some() {
                self.setup_tiles.insert((x, y).into());
            }
            for dx in 0..w {
                for dy in 0..h {
                    tiles.insert(Tile {
                        x: x.saturating_add(dx),
                        y: y.saturating_add(dy),
                    });
                }
            }
        }
        self.snapshot_tiles = tiles.into_iter().collect();
    }

    // Never move another stack's triggers. A WIRED placed on an existing
    // trigger could become active even if all imported triggers are parked.
    pub fn check_existing_triggers(&self, origin: Tile) -> Result<(), String> {
        if self.setup_tiles.is_empty() {
            return Ok(());
        }
        for f in Furniture.all() {
            if let Some(t) = f.tile
                && !f.id.on_wall
                && Kind::from_code(&f.class.code) == Some(Kind::Trigger)
                && self.setup_tiles.contains(&Tile {
                    x: t.x - origin.x,
                    y: t.y - origin.y,
                })
            {
                return Err(format!(
                    "Existing trigger {} at ({}, {}) could activate WIRED during setup. Keep that stack separate.",
                    f.id.number, t.x, t.y
                ));
            }
        }
        Ok(())
    }

    fn row<'a>(&self, p: &'a Preset, k: Kind, i: usize) -> (&'a Row, &'a str) {
        let row = &p.wired.rows(k)[i];
        (row, &p.furni[self.members[&row.wired_id]].class_name)
    }

    pub fn validate_writes(&self, p: &Preset) -> Result<(), String> {
        // Serialize against a temporary identity map only for validation.
        // Never send these buffers. Real sends require confirmed furniture IDs.
        let ids = self.members.keys().map(|&id| (id, id)).collect();
        let vars = self
            .names
            .keys()
            .map(|id| (id.clone(), id.clone()))
            .collect();
        for step in &self.steps {
            if let Op::Save(k, i) = *step {
                let (row, class) = self.row(p, k, i);
                let bindings = self
                    .bindings
                    .get(&row.wired_id)
                    .map_or(&[][..], Vec::as_slice);
                save::build(k, class, row, bindings, &ids, &vars, (0, 0).into(), 0.0)?;
            }
        }
        Ok(())
    }

    fn resolve(
        &self,
        p: &Preset,
        current: &Variables,
        map: &mut Variables,
        skipped: &BTreeSet<String>,
    ) -> Result<(), String> {
        map.clear();
        for (old, name) in &self.names {
            if !skipped.contains(name)
                && let Some(new) = current.get(name)
            {
                map.insert(old.clone(), new.clone());
            }
        }
        for step in &self.steps {
            if let Op::Save(k, i) = *step {
                let (row, class) = self.row(p, k, i);
                if class == "wf_var_reference" {
                    continue;
                }
                for id in &row.variable_ids {
                    if save::remap_variable(id, map).is_err() {
                        let parent = save::variable_parent(id);
                        let name = self.names.get(parent).map_or(parent, String::as_str);
                        return Err(format!(
                            "Variable '{name}' required by {class} was not found. Check the room variable and retry."
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

enum Ack {
    Staging,
    Waiting(Duration),
    Restore(Result<(), String>),
    Finished,
}
struct Write {
    pose: Pose,
    message: Outgoing,
    bytes: Vec<u8>,
    ack: Ack,
    label: String,
}

impl Write {
    fn restore(&mut self, outcome: Result<(), String>) {
        self.pose.restore();
        self.ack = Ack::Restore(outcome);
    }
    fn tick(&mut self, now: Duration, row: &Row) -> Result<bool, String> {
        match &self.ack {
            Ack::Staging => match self.pose.step(now) {
                Ok(true) => {
                    if let Err(why) = row.check_outside() {
                        self.restore(Err(why));
                    } else {
                        Packets.send(self.message, &self.bytes);
                        self.ack = Ack::Waiting(now + Duration::from_secs(8));
                    }
                }
                Ok(false) => {}
                Err(error) => self.restore(Err(error)),
            },
            Ack::Waiting(deadline) if now >= *deadline => {
                self.restore(Err("Save timed out. Check this box before retrying.".into()));
            }
            Ack::Waiting(_) => {}
            Ack::Restore(result) => {
                if self.pose.step(now)? {
                    let result = result.clone();
                    self.ack = Ack::Finished;
                    return result.map(|()| true);
                }
            }
            Ack::Finished => return Err("Save already finished.".into()),
        }
        Ok(false)
    }
}

#[derive(Default)]
struct Catalog {
    map: Variables,
    hash: Option<i32>,
    deadline: Duration,
    done: bool,
    error: Option<String>,
}

impl Catalog {
    fn receive(&mut self, bytes: &[u8]) {
        if self.done || self.error.is_some() {
            return;
        }
        match decode::variable_map(bytes) {
            Err(e) => self.error = Some(e),
            Ok(chunk) => {
                if self.hash.is_some_and(|h| h != chunk.hash) || !chunk.removed.is_empty() {
                    self.error = Some("The variable list changed. Retry to reload it.".into());
                    return;
                }
                self.hash = Some(chunk.hash);
                self.deadline = Clock.open_for() + Duration::from_secs(8);
                self.map.extend(chunk.variables);
                self.done = chunk.is_last_chunk;
            }
        }
    }
}

enum Task {
    Idle,
    Place(Box<Placement>),
    Write(Box<Write>),
    Read(Catalog),
    Release(Box<Pose>),
}

pub(crate) struct Run {
    pub origin: Tile,
    pub base: f32,
    pub helper: Option<Furni>,
    // The active task owns the tile while moving it. Between consecutive
    // operations we keep the same helper, including its original home.
    working: Option<placement::Helper>,
    staging: Option<Staging>,
    check_triggers: bool,
    live: Ids,
    variables: Variables,
    task: Task,
    cursor: usize,
    pub saved: usize,
    pub paused: Option<String>,
    pub always_skip: bool,
    pub skipped: usize,
    skippable: bool,
    skipped_variables: BTreeSet<String>,
    uncertain: BTreeSet<(Tile, String)>,
    pub lost_item: bool,
    /// On cancel let an active snapshot restore itself before discarding it.
    pub stopping: bool,
}

impl Run {
    pub fn new(origin: Tile, base: f32, helper: Option<Furni>, staging: Option<Staging>) -> Self {
        Self {
            origin,
            base,
            helper,
            working: None,
            staging,
            check_triggers: false,
            live: Ids::new(),
            variables: Variables::new(),
            task: Task::Idle,
            cursor: 0,
            saved: 0,
            paused: None,
            always_skip: false,
            skipped: 0,
            skippable: false,
            skipped_variables: BTreeSet::new(),
            uncertain: BTreeSet::new(),
            lost_item: false,
            stopping: false,
        }
    }

    pub fn added(&mut self, f: &Furni) {
        self.moved(f);
        if let Task::Place(task) = &mut self.task {
            task.added(f)
        }
    }
    pub fn moved(&mut self, f: &Furni) {
        if Kind::from_code(&f.class.code) == Some(Kind::Trigger)
            && !self
                .staging
                .as_ref()
                .is_some_and(|s| f.tile.is_some_and(|t| s.contains(t)))
        {
            self.check_triggers = true;
        }
        if let Some(stage) = &mut self.staging {
            stage.changed(f);
        }
    }
    pub fn gone(&mut self, f: &OwnedFurni) {
        if let Task::Place(task) = &mut self.task {
            task.gone(f)
        }
    }
    pub fn removed(&mut self, f: &Furni) {
        if !self.stopping && !f.id.on_wall && self.live.values().any(|id| *id == f.id.number) {
            self.lost_item = true;
            self.paused = Some(format!(
                "Item {} was removed. Stop pasting to protect WIRED links.",
                f.id.number
            ));
        }
    }
    pub fn receive(&mut self, packet: &PacketIn) {
        match (&mut self.task, packet.name) {
            (Task::Read(c), Incoming::WiredAllVariablesDiffs) => c.receive(&packet.body),
            (Task::Write(w), Incoming::WiredSaveSuccess) if matches!(w.ack, Ack::Waiting(_)) => {
                w.restore(Ok(()))
            }
            (Task::Write(w), Incoming::WiredValidationError)
                if matches!(w.ack, Ack::Waiting(_)) =>
            {
                let reason = packet
                    .read::<String>()
                    .unwrap_or_else(|| "WIRED validation failed".into());
                w.restore(Err(reason));
            }
            _ => {}
        }
    }

    pub fn can_skip(&self) -> bool {
        self.paused.is_some()
            && self.skippable
            && !self.stopping
            && !self.lost_item
            && !matches!(&self.task, Task::Place(t) if !t.helper_ready())
    }

    pub fn skip(&mut self, p: &Preset, recipe: &Recipe) -> bool {
        if !self.can_skip() {
            return false;
        }
        let Some(&op) = recipe.steps.get(self.cursor) else {
            return false;
        };
        if let Task::Place(t) = &self.task
            && t.sent()
            && t.live().is_none()
        {
            // A late drop has no request ID. Don't let it become another
            // identical item's room ID at this location.
            self.uncertain.insert(t.destination());
        }
        if let Op::Save(Kind::Variable, i) = op {
            self.skipped_variables
                .insert(p.wired.variables[i].config.clone());
        }
        let reason = self.paused.take().unwrap();
        let label = self.status(recipe, p);
        if reason.starts_with(&label) {
            Chat.notice(format!("Skipped. {reason}"));
        } else {
            Chat.notice(format!("Skipped. {label}. {reason}"));
        }
        self.skippable = false;
        self.skipped += 1;
        self.cursor += 1;
        self.task = Task::Idle;
        true
    }

    pub fn retry(&mut self) {
        if self.lost_item {
            return;
        }
        self.paused = None;
        match &mut self.task {
            Task::Place(t) => t.retry(),
            Task::Read(_) => self.task = Task::Idle,
            _ => {}
        }
    }

    pub fn cancel(&mut self) -> bool {
        if let Some(mut helper) = self.working.take() {
            helper.cancel();
        }
        match &mut self.task {
            Task::Write(w) if !self.stopping => {
                self.stopping = true;
                self.paused = None;
                if matches!(w.ack, Ack::Staging) {
                    w.restore(Ok(()))
                }
                return false;
            }
            Task::Write(w) => w.pose.cancel(),
            Task::Place(t) => t.cancel(),
            Task::Release(t) => t.cancel(),
            _ => {}
        }
        true
    }

    pub fn summary(&self) -> String {
        let label = if self.saved == 1 { "WIRED" } else { "WIREDs" };
        let mut summary = format!("{} placed, {} {label} saved", self.live.len(), self.saved);
        if self.skipped > 0 {
            summary.push_str(&format!(", {} skipped", self.skipped));
        }
        if let Some(stage) = &self.staging
            && stage.count() > 0
            && let Some(anchor) = stage.anchor()
        {
            summary.push_str(&format!(
                ", {} parked at ({}, {})",
                stage.count(),
                anchor.x,
                anchor.y
            ));
        }
        summary
    }
    pub fn progress(&self, recipe: &Recipe) -> f32 {
        self.cursor as f32 / recipe.steps.len().max(1) as f32
    }
    pub fn status(&self, recipe: &Recipe, p: &Preset) -> String {
        if self.stopping {
            return "Restoring snapshot furniture…".into();
        }
        if let Some(Op::Release(i)) = recipe.steps.get(self.cursor) {
            let f = &p.furni[*i];
            let id = self.live.get(&f.id).copied().unwrap_or_default();
            return format!(
                "Moving {}, room ID {id} to ({}, {}), Z {:.2}",
                f.class_name,
                self.origin.x + f.location.x,
                self.origin.y + f.location.y,
                self.base + f.location.z
            );
        }
        match &self.task {
            Task::Place(t) => t.status(),
            Task::Write(w) => w.label.clone(),
            Task::Read(_) => "Refreshing variable IDs by name…".into(),
            Task::Release(_) => "Moving triggers…".into(),
            Task::Idle => match recipe.steps.get(self.cursor) {
                Some(Op::Place(i)) => format!("Placing {}", p.furni[*i].class_name),
                Some(Op::Save(k, i)) => format!("Setting up {}", recipe.row(p, *k, *i).1),
                Some(Op::Refresh) => "Refreshing room variables…".into(),
                Some(Op::Release(_)) => "Moving triggers…".into(),
                None => "Finishing…".into(),
            },
        }
    }

    pub fn tick(
        &mut self,
        p: &Preset,
        recipe: &Recipe,
        inventory: &[Supply],
    ) -> Result<bool, String> {
        if self.paused.is_some() {
            // A helper returning home may make a paused placement safe to skip.
            if self.always_skip {
                self.skip(p, recipe);
            }
            return Ok(false);
        }
        // Only individual operations opt in. Safety checks, in-flight saves,
        // snapshot recovery and trigger movement can never be skipped.
        self.skippable = false;
        let now = Clock.open_for();
        // A failed task can be skipped before it takes the previous tile.
        // Never let that bypass cleanup at the end of a placement batch.
        if !matches!(recipe.steps.get(self.cursor), Some(Op::Place(_)))
            && !matches!(recipe.steps.get(self.cursor), Some(Op::Release(_)) if self.skipped == 0)
            && let Some(helper) = &mut self.working
        {
            if !helper.restore(now)? {
                return Ok(false);
            }
            self.working = None;
        }
        let Some(&op) = recipe.steps.get(self.cursor) else {
            return Ok(true);
        };
        if self.skipped > 0 && matches!(op, Op::Release(_)) {
            // An incomplete layout must never be activated.
            return Ok(true);
        }
        let next = recipe.steps.get(self.cursor + 1);
        let parking = self.staging.as_ref().and_then(Staging::anchor);
        if recipe.trigger_count > 0 {
            let stage = self
                .staging
                .as_ref()
                .ok_or("Choose a spot for the triggers before starting.")?;
            let required = if self.helper.is_some() {
                1
            } else {
                recipe.trigger_count
            };
            if stage.tiles.len() != required {
                return Err("Choose a level spot with enough space for all the triggers.".into());
            }
        }
        if self.check_triggers && !self.stopping && !matches!(op, Op::Release(_)) {
            recipe.check_existing_triggers(self.origin)?;
            self.check_triggers = false;
        }
        // Check the live set between operations. During a drop or move the
        // arriving/departing ID is reconciled by that task's acknowledgement.
        if !self.stopping
            && let Some(stage) = self.staging.as_mut()
        {
            if matches!(self.task, Task::Idle) {
                let verify = match op {
                    Op::Place(i) => p.furni[i].is_trigger(),
                    Op::Release(_) | Op::Save(..) => true,
                    Op::Refresh => false,
                };
                if self.working.is_some() && matches!(op, Op::Place(_)) {
                    stage.preparing(self.helper.as_ref().map(|f| f.id))?;
                } else {
                    stage.check(verify)?;
                }
            } else if matches!((&self.task, op), (Task::Place(t), Op::Place(i)) if !t.sent() && p.furni[i].is_trigger())
            {
                stage.preparing(self.helper.as_ref().map(|f| f.id))?;
            } else if matches!(&self.task, Task::Write(w) if matches!(w.ack, Ack::Staging)) {
                stage.check(false)?;
            }
        }
        if matches!(self.task, Task::Idle) {
            self.task = match op {
                Op::Place(i) => {
                    let f = &p.furni[i];
                    self.skippable = true;
                    let mut task = if f.is_trigger() {
                        let stage = self.staging.as_ref().ok_or("Missing staging area.")?;
                        let tile = stage.next_slot()?;
                        let mut parked = f.clone();
                        parked.location = Location { x: 0, y: 0, z: 0.0 };
                        // Use the chosen floor Z for the whole batch. A helper may
                        // cover this one square only while parking the next trigger.
                        inventory[i].start(&parked, tile, stage.height, self.helper.as_ref())?
                    } else {
                        let mut task = inventory[i]
                            .start(f, self.origin, self.base, self.helper.as_ref())
                            .map_err(|why| {
                                format!(
                                    "{} at ({}, {}). {why}",
                                    f.class_name,
                                    self.origin.x + f.location.x,
                                    self.origin.y + f.location.y
                                )
                            })?;
                        task.exclude(parking);
                        task
                    };
                    if !self.uncertain.is_empty() && self.uncertain.contains(&task.destination()) {
                        return Err(format!(
                            "An earlier {} drop here is still unconfirmed.",
                            f.class_name
                        ));
                    }
                    if let Some(helper) = self.working.take() {
                        task.resume_helper(helper);
                    }
                    self.skippable = false;
                    Task::Place(Box::new(task))
                }
                Op::Release(i) => {
                    if self.stopping
                        || self.saved != recipe.saves
                        || self.live.len() != p.furni.len()
                    {
                        return Err(
                            "Triggers must stay parked until all WIRED saves are confirmed.".into(),
                        );
                    }
                    let f = &p.furni[i];
                    let stage = self.staging.as_ref().ok_or("Missing staging area.")?;
                    let id = *self
                        .live
                        .get(&f.id)
                        .ok_or("Trigger has no confirmed parking ID.")?;
                    Task::Release(Box::new(Pose::release(
                        f,
                        id,
                        stage.slot(id)?,
                        stage.height,
                        self.origin,
                        self.base,
                        self.helper.as_ref(),
                    )?))
                }
                Op::Save(kind, i) => {
                    self.skippable = true;
                    let (row, class) = recipe.row(p, kind, i);
                    let id = self
                        .live
                        .get(&row.wired_id)
                        .ok_or("WIRED box has no room ID.")?;
                    let bindings = recipe
                        .bindings
                        .get(&row.wired_id)
                        .map_or(&[][..], Vec::as_slice);
                    let (message, bytes) = save::build(
                        kind,
                        class,
                        row,
                        bindings,
                        &self.live,
                        &self.variables,
                        self.origin,
                        self.base,
                    )
                    .map_err(|e| format!("{class}, room ID {id}. {e}"))?;
                    let mut pose = Pose::new(
                        bindings,
                        &self.live,
                        self.origin,
                        self.base,
                        self.helper.as_ref(),
                    )?;
                    pose.exclude(parking);
                    self.skippable = false;
                    Task::Write(Box::new(Write {
                        pose,
                        message,
                        bytes,
                        ack: Ack::Staging,
                        label: format!("Setting up {class}, room ID {id}"),
                    }))
                }
                Op::Refresh => {
                    Outgoing::WiredGetAllVariablesDiffs.send(0i32);
                    Task::Read(Catalog {
                        deadline: now + Duration::from_secs(8),
                        ..Default::default()
                    })
                }
            };
        }
        match (&mut self.task, op) {
            (Task::Place(t), Op::Place(i)) => {
                let f = &p.furni[i];
                let more = matches!(next, Some(Op::Place(_)));
                let Some(id) = t.batch_step(now, more).map_err(|why| {
                    self.skippable = !f.is_trigger() || !t.sent();
                    format!("{}. {why}", t.status())
                })?
                else {
                    return Ok(false);
                };
                if self.live.values().any(|&old| old == id) {
                    return Err("A room ID was assigned twice. Stop pasting.".into());
                }
                let find = |v: &&Value| v["furniId"].as_i64() == Some(i64::from(f.id));
                self.skippable = true;
                placement::apply_extras(
                    id,
                    &f.class_name,
                    p.ads.iter().find(find),
                    p.recolorables.iter().find(find),
                )
                .inspect_err(|_| t.cancel())?;
                self.skippable = false;
                self.live.insert(f.id, id);
                if f.is_trigger() {
                    self.staging
                        .as_mut()
                        .ok_or("Missing staging area.")?
                        .confirm(id, Direction::ALL[f.rotation as usize])?;
                }
                if more {
                    self.working = t.take_helper();
                }
            }
            (Task::Release(pose), Op::Release(i)) => {
                let id = self.live[&p.furni[i].id];
                if !pose
                    .release_step(now, &mut self.working, matches!(next, Some(Op::Release(_))))
                    .map_err(|e| format!("Trigger {id}. {e}"))?
                {
                    return Ok(false);
                }
                self.staging
                    .as_mut()
                    .ok_or("Missing staging area.")?
                    .release(id);
            }
            (Task::Write(w), Op::Save(kind, i)) => {
                match w.tick(now, recipe.row(p, kind, i).0) {
                    Ok(false) => return Ok(false),
                    Ok(true) => self.saved += 1,
                    Err(why) => {
                        let message = format!("{}. {why}", w.label);
                        if matches!(w.ack, Ack::Finished) {
                            self.task = Task::Idle;
                            self.skippable = true;
                            if self.stopping {
                                return Ok(true);
                            }
                        }
                        return Err(message);
                    }
                }
                if self.stopping {
                    return Ok(true);
                }
            }
            (Task::Read(c), Op::Refresh) => {
                self.skippable = true;
                if let Some(why) = &c.error {
                    return Err(why.clone());
                }
                if !c.done {
                    if now >= c.deadline {
                        return Err(
                            "No complete variable catalog. Retry to request it again.".into()
                        );
                    }
                    return Ok(false);
                }
                recipe.resolve(p, &c.map, &mut self.variables, &self.skipped_variables)?;
                self.skippable = false;
            }
            _ => return Err("The paste step changed unexpectedly.".into()),
        }
        self.cursor += 1;
        self.task = Task::Idle;
        Ok(self.cursor == recipe.steps.len())
    }
}
